//! Deterministic local resource provider for Blitz CSS image layers.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::Engine as _;
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request, Url};
use regex::Regex;
use sha2::{Digest, Sha256};

const MAX_RESOURCE_BYTES: u64 = 64 * 1024 * 1024;
const NETWORK_TIMEOUT_SECONDS: u64 = 10;
static REFRESHED_URLS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
static VERIFIED_MEDIA_PATHS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

#[derive(Clone)]
struct NetworkConfig {
    cache_dir: PathBuf,
    allowed: Vec<String>,
    refresh: bool,
}

impl NetworkConfig {
    fn from_environment() -> Result<Option<Self>, String> {
        let allowed = std::env::var("RW_NETWORK_ALLOW")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_lowercase)
            .collect::<Vec<_>>();
        if allowed.is_empty() {
            return Ok(None);
        }
        let cache_dir = std::env::var_os("RW_ASSET_CACHE_DIR")
            .map(PathBuf::from)
            .ok_or_else(|| {
                "RW_ASSET_CACHE_DIR is required when RW_NETWORK_ALLOW is enabled".to_owned()
            })?;
        let refresh = std::env::var("RW_NETWORK_REFRESH")
            .is_ok_and(|value| matches!(value.to_ascii_lowercase().as_str(), "1" | "true" | "yes"));
        Ok(Some(Self {
            cache_dir,
            allowed,
            refresh,
        }))
    }

    fn allows(&self, url: &Url) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };
        let host = host.to_ascii_lowercase();
        let port = url.port_or_known_default().unwrap_or(0);
        self.allowed.iter().any(|entry| {
            let (pattern, expected_port) = if let Some((host, port)) = entry.rsplit_once(':') {
                match port.parse::<u16>() {
                    Ok(port) if !host.contains(':') => (host, Some(port)),
                    _ => (entry.as_str(), None),
                }
            } else {
                (entry.as_str(), None)
            };
            let host_matches = if let Some(suffix) = pattern.strip_prefix("*.") {
                host == suffix || host.ends_with(&format!(".{suffix}"))
            } else {
                host == pattern
            };
            host_matches && expected_port.is_none_or(|port_expected| port == port_expected)
        })
    }

    fn cache_paths(&self, url: &Url) -> (PathBuf, PathBuf) {
        let key = digest_hex(url.as_str().as_bytes());
        (
            self.cache_dir.join(format!("{key}.bin")),
            self.cache_dir.join(format!("{key}.sha256")),
        )
    }

    fn fetch(&self, url: &Url) -> Result<Vec<u8>, String> {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(format!("network provider only accepts HTTP(S): {url}"));
        }
        if !self.allows(url) {
            return Err(format!("network resource host is not allowlisted: {url}"));
        }
        let (body_path, digest_path) = self.cache_paths(url);
        let refresh_now = self.refresh
            && REFRESHED_URLS
                .get_or_init(|| Mutex::new(HashSet::new()))
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(url.as_str().to_owned());
        if !refresh_now && body_path.exists() {
            let body = read_limited(&body_path)
                .map_err(|error| format!("cached network resource is unreadable: {error}"))?;
            let expected = fs::read_to_string(&digest_path)
                .map_err(|error| format!("cached network digest is missing: {error}"))?;
            let actual = digest_hex(&body);
            if expected.trim() != actual {
                return Err(format!(
                    "cached network resource failed SHA-256 verification: {url}"
                ));
            }
            return Ok(body);
        }
        let config = ureq::Agent::config_builder()
            // ureq deliberately does not select native-tls automatically when the
            // default Rustls provider is absent. Without this explicit provider every
            // allowlisted HTTPS asset fails before a request is sent, even though the
            // crate was compiled with native-tls.
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .provider(ureq::tls::TlsProvider::NativeTls)
                    .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                    .build(),
            )
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(NETWORK_TIMEOUT_SECONDS)))
            .build();
        let agent: ureq::Agent = config.into();
        let mut response = agent
            .get(url.as_str())
            .call()
            .map_err(|error| format!("network resource request failed for {url}: {error}"))?;
        if response.status().as_u16() != 200 {
            return Err(format!(
                "network resource returned HTTP {} for {url}",
                response.status()
            ));
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_RESOURCE_BYTES)
            .read_to_vec()
            .map_err(|error| format!("cannot read network resource {url}: {error}"))?;
        fs::create_dir_all(&self.cache_dir).map_err(|error| {
            format!(
                "cannot create network asset cache {}: {error}",
                self.cache_dir.display()
            )
        })?;
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let temporary_body = self
            .cache_dir
            .join(format!("body-{}-{nonce}.tmp", std::process::id()));
        let temporary_digest = self
            .cache_dir
            .join(format!("digest-{}-{nonce}.tmp", std::process::id()));
        let digest = digest_hex(&body);
        fs::write(&temporary_body, &body)
            .and_then(|()| fs::write(&temporary_digest, format!("{digest}\n")))
            .and_then(|()| {
                if body_path.exists() {
                    fs::remove_file(&body_path)?;
                }
                fs::rename(&temporary_body, &body_path)?;
                if digest_path.exists() {
                    fs::remove_file(&digest_path)?;
                }
                fs::rename(&temporary_digest, &digest_path)
            })
            .map_err(|error| format!("cannot publish network asset cache: {error}"))?;
        Ok(body)
    }
}

fn digest_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) struct LocalAssetProvider {
    base_dir: PathBuf,
    network: Result<Option<NetworkConfig>, String>,
}

impl LocalAssetProvider {
    pub(crate) fn new(base_dir: Option<&Path>) -> Self {
        let base_dir = base_dir
            .map(Path::to_owned)
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            base_dir,
            network: NetworkConfig::from_environment(),
        }
    }
}

impl NetProvider for LocalAssetProvider {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        if request.method.as_str() != "GET" {
            handler.error(request.url.to_string(), "only GET is supported".to_owned());
            return;
        }
        if request
            .signal
            .as_ref()
            .is_some_and(blitz_traits::net::AbortSignal::aborted)
        {
            handler.error(request.url.to_string(), "request was aborted".to_owned());
            return;
        }
        match self.load_url(&request.url) {
            Ok(bytes) => handler.bytes(request.url.to_string(), Bytes::from(bytes)),
            Err(error) => handler.error(request.url.to_string(), error),
        }
    }
}

impl LocalAssetProvider {
    fn load_url(&self, url: &Url) -> Result<Vec<u8>, String> {
        let bytes = match url.scheme() {
            "http" | "https" => match &self.network {
                Ok(Some(network)) => network.fetch(url),
                Ok(None) => Err(format!("network resource fetching is disabled: {url}")),
                Err(error) => Err(error.clone()),
            },
            _ => load_url(url, &self.base_dir),
        }?;
        if url.path().to_ascii_lowercase().ends_with(".css")
            && let Ok(css) = std::str::from_utf8(&bytes)
        {
            let bridged = crate::bridge_svg_text_anchor_css(css);
            if bridged != css {
                return Ok(bridged.into_bytes());
            }
        }
        Ok(bytes)
    }
}

pub(crate) fn base_url(base_dir: Option<&Path>) -> Option<String> {
    let directory = base_dir
        .map(Path::to_owned)
        .or_else(|| std::env::current_dir().ok())?;
    let canonical = fs::canonicalize(&directory).unwrap_or(directory);
    Url::from_directory_path(canonical).ok().map(Into::into)
}

fn load_url(url: &Url, base_dir: &Path) -> Result<Vec<u8>, String> {
    match url.scheme() {
        "file" => {
            let path = url
                .to_file_path()
                .map_err(|()| format!("invalid file URL: {url}"))?;
            read_limited(&path)
        }
        "data" => decode_data_url(url.as_str()),
        "http" | "https" => Err(format!("network resource fetching is disabled: {url}")),
        scheme => {
            let path = base_dir.join(url.path().trim_start_matches('/'));
            if path.exists() {
                read_limited(&path)
            } else {
                Err(format!("unsupported resource URL scheme '{scheme}': {url}"))
            }
        }
    }
}

pub(crate) fn load_reference(specifier: &str, base_dir: Option<&Path>) -> Result<Vec<u8>, String> {
    let specifier = specifier.trim();
    let lower = specifier.to_ascii_lowercase();
    if lower.starts_with("data:") {
        return decode_data_url(specifier);
    }
    if lower.starts_with("http:") || lower.starts_with("https:") {
        let url = Url::parse(specifier)
            .map_err(|error| format!("invalid network resource URL {specifier}: {error}"))?;
        let network = NetworkConfig::from_environment()?
            .ok_or_else(|| format!("network resource fetching is disabled: {specifier}"))?;
        return network.fetch(&url);
    }
    if let Ok(url) = Url::parse(specifier) {
        if url.scheme() == "file" {
            let path = url
                .to_file_path()
                .map_err(|()| format!("invalid file URL: {url}"))?;
            return read_limited(&path);
        }
        return Err(format!("unsupported resource URL: {specifier}"));
    }
    let path = specifier
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .replace("%20", " ");
    let base_dir = base_dir.unwrap_or_else(|| Path::new("."));
    read_limited(&base_dir.join(path))
}

pub(crate) fn resolve_media_reference(
    source: &str,
    base_dir: Option<&Path>,
) -> Result<PathBuf, String> {
    let source = source.trim();
    let lower = source.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let url = Url::parse(source)
            .map_err(|error| format!("invalid network media URL {source}: {error}"))?;
        let network = NetworkConfig::from_environment()?
            .ok_or_else(|| format!("network resource fetching is disabled: {source}"))?;
        let (body_path, _) = network.cache_paths(&url);
        let verified = VERIFIED_MEDIA_PATHS
            .get_or_init(|| Mutex::new(HashSet::new()))
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&body_path);
        if verified && body_path.exists() {
            return Ok(body_path);
        }
        network.fetch(&url)?;
        VERIFIED_MEDIA_PATHS
            .get_or_init(|| Mutex::new(HashSet::new()))
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(body_path.clone());
        return Ok(body_path);
    }
    if lower.starts_with("//")
        || lower.starts_with("blob:")
        || lower.starts_with("data:")
        || lower.starts_with("file:")
    {
        return Err(format!("unsupported media resource URL: {source}"));
    }
    let path = Path::new(source);
    Ok(if path.is_absolute() {
        path.to_owned()
    } else {
        base_dir.unwrap_or_else(|| Path::new(".")).join(path)
    })
}

/// Resolves and pins every explicit HTTP(S) reference when network policy is enabled.
/// This runs before frame/artifact cache keys are finalized, so remote body changes
/// invalidate all downstream caches even though the resource URL stays unchanged.
pub(crate) fn pin_network_dependencies(source: &str, hasher: &mut Sha256) -> Result<(), String> {
    let Some(network) = NetworkConfig::from_environment()? else {
        return Ok(());
    };
    let mut visited = HashSet::new();
    scan_network_text(source, None, &network, hasher, &mut visited, 0)
}

fn scan_network_text(
    text: &str,
    base_url: Option<&Url>,
    network: &NetworkConfig,
    hasher: &mut Sha256,
    visited: &mut HashSet<String>,
    depth: usize,
) -> Result<(), String> {
    static ABSOLUTE_URL: OnceLock<Regex> = OnceLock::new();
    static CSS_URL: OnceLock<Regex> = OnceLock::new();
    let absolute = ABSOLUTE_URL.get_or_init(|| {
        Regex::new(r#"(?i)https?://[^\s"'<>)]+"#).expect("constant absolute URL regex")
    });
    for matched in absolute.find_iter(text) {
        let reference = matched.as_str().trim_end_matches([',', ';']);
        pin_network_url(reference, None, network, hasher, visited, depth)?;
    }
    let css_url = CSS_URL.get_or_init(|| {
        Regex::new(r#"(?is)url\(\s*(?:['"]([^'"]+)['"]|([^'")\s]+))\s*\)"#)
            .expect("constant CSS URL regex")
    });
    for capture in css_url.captures_iter(text) {
        if let Some(reference) = capture.get(1).or_else(|| capture.get(2)) {
            pin_network_url(
                reference.as_str(),
                base_url,
                network,
                hasher,
                visited,
                depth,
            )?;
        }
    }
    Ok(())
}

fn pin_network_url(
    reference: &str,
    base_url: Option<&Url>,
    network: &NetworkConfig,
    hasher: &mut Sha256,
    visited: &mut HashSet<String>,
    depth: usize,
) -> Result<(), String> {
    let lower = reference.trim().to_ascii_lowercase();
    if reference.trim().is_empty()
        || lower.starts_with("data:")
        || lower.starts_with('#')
        || lower.starts_with("blob:")
    {
        return Ok(());
    }
    let url = if lower.starts_with("http://") || lower.starts_with("https://") {
        Url::parse(reference.trim())
    } else if let Some(base) = base_url {
        base.join(reference.trim())
    } else {
        return Ok(());
    }
    .map_err(|error| format!("invalid network resource reference {reference}: {error}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Ok(());
    }
    let key = url.as_str().to_owned();
    if !visited.insert(key) {
        return Ok(());
    }
    let bytes = network.fetch(&url)?;
    hasher.update(b"\0network-asset\0");
    hasher.update(url.as_str().as_bytes());
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(&bytes);
    if depth < 8
        && (url.path().to_ascii_lowercase().ends_with(".css")
            || bytes.starts_with(b"@import")
            || String::from_utf8_lossy(&bytes).contains("url("))
    {
        scan_network_text(
            &String::from_utf8_lossy(&bytes),
            Some(&url),
            network,
            hasher,
            visited,
            depth + 1,
        )?;
    }
    let path = url.path().to_ascii_lowercase();
    let javascript = Path::new(&path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| matches!(extension, "js" | "mjs" | "cjs"));
    if depth < 8 && javascript {
        scan_module_text(
            &String::from_utf8_lossy(&bytes),
            &url,
            network,
            hasher,
            visited,
            depth + 1,
        )?;
    }
    Ok(())
}

fn scan_module_text(
    source: &str,
    base_url: &Url,
    network: &NetworkConfig,
    hasher: &mut Sha256,
    visited: &mut HashSet<String>,
    depth: usize,
) -> Result<(), String> {
    static STATIC_IMPORT: OnceLock<Regex> = OnceLock::new();
    static DYNAMIC_IMPORT: OnceLock<Regex> = OnceLock::new();
    let static_import = STATIC_IMPORT.get_or_init(|| {
        Regex::new(r#"(?m)(?:import|export)\s+(?:[^;'\"]*?\s+from\s+)?['\"]([^'\"]+)['\"]"#)
            .expect("constant remote static import regex")
    });
    let dynamic_import = DYNAMIC_IMPORT.get_or_init(|| {
        Regex::new(r#"(?m)import\s*\(\s*['\"]([^'\"]+)['\"]\s*\)"#)
            .expect("constant remote dynamic import regex")
    });
    for capture in static_import
        .captures_iter(source)
        .chain(dynamic_import.captures_iter(source))
    {
        let Some(specifier) = capture.get(1) else {
            continue;
        };
        let specifier = specifier.as_str();
        let resolved = if specifier.starts_with("http://") || specifier.starts_with("https://") {
            Url::parse(specifier)
        } else if specifier.starts_with("./") || specifier.starts_with("../") {
            base_url.join(specifier)
        } else {
            return Err(format!(
                "remote module uses an unsupported bare specifier: {specifier}"
            ));
        }
        .map_err(|error| format!("invalid remote module specifier {specifier}: {error}"))?;
        pin_network_url(resolved.as_str(), None, network, hasher, visited, depth)?;
    }
    Ok(())
}

/// Loads an already pinned remote ES-module graph into canonical URL -> source text.
pub(crate) fn remote_module_graph(entry: &str) -> Result<HashMap<String, String>, String> {
    let network = NetworkConfig::from_environment()?
        .ok_or_else(|| format!("network resource fetching is disabled: {entry}"))?;
    let entry = Url::parse(entry)
        .map_err(|error| format!("invalid remote module entry {entry}: {error}"))?;
    let mut graph = HashMap::new();
    let mut visited = HashSet::new();
    collect_remote_module(&entry, &network, &mut graph, &mut visited)?;
    Ok(graph)
}

fn collect_remote_module(
    url: &Url,
    network: &NetworkConfig,
    graph: &mut HashMap<String, String>,
    visited: &mut HashSet<String>,
) -> Result<(), String> {
    static STATIC_IMPORT: OnceLock<Regex> = OnceLock::new();
    static DYNAMIC_IMPORT: OnceLock<Regex> = OnceLock::new();
    let canonical = url.to_string();
    if !visited.insert(canonical.clone()) {
        return Ok(());
    }
    let bytes = network.fetch(url)?;
    let source =
        String::from_utf8(bytes).map_err(|_| format!("remote module is not UTF-8: {canonical}"))?;
    graph.insert(canonical.clone(), source.clone());
    let static_import = STATIC_IMPORT.get_or_init(|| {
        Regex::new(r#"(?m)(?:import|export)\s+(?:[^;'\"]*?\s+from\s+)?['\"]([^'\"]+)['\"]"#)
            .expect("constant graph static import regex")
    });
    let dynamic_import = DYNAMIC_IMPORT.get_or_init(|| {
        Regex::new(r#"(?m)import\s*\(\s*['\"]([^'\"]+)['\"]\s*\)"#)
            .expect("constant graph dynamic import regex")
    });
    for capture in static_import
        .captures_iter(&source)
        .chain(dynamic_import.captures_iter(&source))
    {
        let Some(specifier) = capture.get(1) else {
            continue;
        };
        let specifier = specifier.as_str();
        let resolved = if specifier.starts_with("http://") || specifier.starts_with("https://") {
            Url::parse(specifier)
        } else if specifier.starts_with("./") || specifier.starts_with("../") {
            url.join(specifier)
        } else {
            return Err(format!(
                "remote module uses an unsupported bare specifier: {specifier}"
            ));
        }
        .map_err(|error| format!("invalid remote module specifier {specifier}: {error}"))?;
        collect_remote_module(&resolved, network, graph, visited)?;
    }
    Ok(())
}

fn read_limited(path: &Path) -> Result<Vec<u8>, String> {
    let metadata = fs::metadata(path)
        .map_err(|error| format!("failed to stat resource {}: {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("resource is not a file: {}", path.display()));
    }
    if metadata.len() > MAX_RESOURCE_BYTES {
        return Err(format!(
            "resource {} exceeds the {MAX_RESOURCE_BYTES}-byte limit",
            path.display()
        ));
    }
    fs::read(path).map_err(|error| format!("failed to read resource {}: {error}", path.display()))
}

fn decode_data_url(url: &str) -> Result<Vec<u8>, String> {
    let payload = url
        .strip_prefix("data:")
        .and_then(|rest| rest.split_once(',').map(|(_, payload)| payload))
        .ok_or_else(|| "malformed data URL".to_owned())?;
    let header = &url[5..url.find(',').unwrap_or(url.len())];
    let bytes = if header.to_ascii_lowercase().ends_with(";base64") {
        base64::engine::general_purpose::STANDARD
            .decode(payload)
            .map_err(|error| format!("invalid base64 data URL: {error}"))?
    } else {
        percent_decode(payload)?
    };
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_RESOURCE_BYTES {
        return Err(format!(
            "data URL exceeds the {MAX_RESOURCE_BYTES}-byte limit"
        ));
    }
    Ok(bytes)
}

fn percent_decode(value: &str) -> Result<Vec<u8>, String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = bytes
                .get(index + 1)
                .and_then(|value| (*value as char).to_digit(16))
                .ok_or_else(|| "invalid percent escape in data URL".to_owned())?;
            let low = bytes
                .get(index + 2)
                .and_then(|value| (*value as char).to_digit(16))
                .ok_or_else(|| "invalid percent escape in data URL".to_owned())?;
            decoded.push(u8::try_from(high * 16 + low).unwrap_or(0));
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    Ok(decoded)
}

#[cfg(test)]
mod tests {
    use super::{decode_data_url, percent_decode};

    #[test]
    fn data_url_decoder_handles_base64_and_percent_escapes() {
        assert_eq!(
            decode_data_url("data:text/plain;base64,SGVsbG8=").unwrap(),
            b"Hello"
        );
        assert_eq!(
            percent_decode("%3Csvg%3E%20%2B%3C/svg%3E").unwrap(),
            b"<svg> +</svg>"
        );
        assert!(decode_data_url("data:text/plain;base64,***").is_err());
        assert!(percent_decode("%2").is_err());
    }
}
