//! Deterministic local resource provider for Blitz CSS image layers.

use std::{
    fs,
    path::{Path, PathBuf},
};

use base64::Engine as _;
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request, Url};

const MAX_RESOURCE_BYTES: u64 = 64 * 1024 * 1024;

pub(crate) struct LocalAssetProvider {
    base_dir: PathBuf,
}

impl LocalAssetProvider {
    pub(crate) fn new(base_dir: Option<&Path>) -> Self {
        let base_dir = base_dir
            .map(Path::to_owned)
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        Self { base_dir }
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
        match load_url(&request.url, &self.base_dir) {
            Ok(bytes) => handler.bytes(request.url.to_string(), Bytes::from(bytes)),
            Err(error) => handler.error(request.url.to_string(), error),
        }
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
        return Err(format!(
            "network resource fetching is disabled: {specifier}"
        ));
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
