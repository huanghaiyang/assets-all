pub mod ambientcg;
pub mod cgbookcase;
pub mod kenney;
pub mod polyhaven;
pub mod polypizza;
pub mod sharetextures;
pub mod sketchfab;
pub mod smithsonian;
pub mod texturecan;

use crate::models::*;
use anyhow::{bail, Result};
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// A source adapter. Adding a new website means implementing this trait and
/// registering it in [`ProviderRegistry`]; catalog caching, the download
/// engine, local library storage, and the UI are all provider-agnostic.
#[async_trait]
pub trait AssetProvider: Send + Sync {
    fn info(&self) -> ProviderInfo;

    async fn fetch_catalog(&self, kind: AssetKind) -> Result<Vec<AssetSummary>>;

    async fn fetch_file_catalog(&self, asset_id: &str, kind: AssetKind) -> Result<FileCatalog>;

    async fn resolve_download(&self, req: &ResolveRequest) -> Result<ResolvedDownload>;
}

pub struct ProviderRegistry {
    providers: HashMap<String, Arc<dyn AssetProvider>>,
}

impl ProviderRegistry {
    pub fn new() -> Self {
        Self {
            providers: HashMap::new(),
        }
    }

    pub fn register(&mut self, provider: Arc<dyn AssetProvider>) {
        let id = provider.info().id;
        self.providers.insert(id, provider);
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn AssetProvider>> {
        self.providers.get(id).cloned()
    }

    pub fn list(&self) -> Vec<ProviderInfo> {
        // Curated display order in the UI: flagship source first, then the
        // other integrated sources in the order they were added.
        const ORDER: &[&str] = &[
            "polyhaven",
            "ambientcg",
            "polypizza",
            "sketchfab",
            "cgbookcase",
            "texturecan",
            "sharetextures",
            "kenney",
            "smithsonian",
        ];
        let mut items: Vec<ProviderInfo> = self.providers.values().map(|p| p.info()).collect();
        items.sort_by_key(|info| {
            ORDER
                .iter()
                .position(|id| info.id.as_str() == *id)
                .unwrap_or(ORDER.len())
        });
        items
    }
}

impl Default for ProviderRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Normalize and validate a path that will be joined under a managed directory.
/// Rejects traversal (`..`), absolute paths, drive prefixes, and Windows-hostile names.
pub fn sanitize_relative_path(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("路径为空");
    }
    let normalized = trimmed.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') {
        bail!("路径非法：{input}");
    }

    let mut parts = Vec::new();
    for comp in normalized.split('/') {
        if comp.is_empty() || comp == "." || comp == ".." {
            bail!("路径片段非法：{input}");
        }
        if comp.ends_with('.') || comp.ends_with(' ') {
            bail!("路径片段不能以点或空格结尾：{input}");
        }
        if comp.len() > 180 {
            bail!("路径片段过长：{input}");
        }
        if comp
            .chars()
            .any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
        {
            bail!("路径包含非法字符：{input}");
        }
        let stem = comp.split('.').next().unwrap_or(comp).to_ascii_uppercase();
        let is_reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit());
        if is_reserved {
            bail!("路径使用了系统保留名称：{input}");
        }
        parts.push(comp);
    }
    Ok(parts.join("/"))
}

/// Parse an ISO-like date/datetime string (`YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SS...`)
/// into a Unix timestamp (UTC). Returns `None` when the input cannot be parsed.
pub fn parse_date_to_unix(input: &str) -> Option<i64> {
    let text = input.trim();
    if text.len() < 10 {
        return None;
    }
    let date_part = &text[..10];
    let mut parts = date_part.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || year < 1970 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let mut seconds = 0i64;
    let rest = text.get(10..).unwrap_or("");
    if let Some(time_part) = rest.trim_start_matches(['T', ' ']).split(['Z', '+', '.']).next() {
        let mut t = time_part.split(':');
        let hour: i64 = t.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let minute: i64 = t.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let second: i64 = t.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        if (0..=23).contains(&hour) && (0..=59).contains(&minute) && (0..=60).contains(&second) {
            seconds = hour * 3600 + minute * 60 + second;
        }
    }
    Some(days * 86_400 + seconds)
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((month as i64) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn filename_from_url(url: &str) -> Result<String> {
    let no_fragment = url.split('#').next().unwrap_or(url);
    let no_query = no_fragment.split('?').next().unwrap_or(no_fragment);
    let segment = no_query.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if segment.is_empty() {
        bail!("无法从 URL 解析文件名：{url}");
    }
    let decoded = urlencoding::decode(segment)
        .map(|s| s.into_owned())
        .unwrap_or_else(|_| segment.to_string());
    let safe = sanitize_relative_path(&decoded)?;
    if safe.contains('/') {
        bail!("文件名非法：{decoded}");
    }
    Ok(safe)
}

pub const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

pub fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '&' {
            if let Some(rel) = chars[i..].iter().position(|c| *c == ';').filter(|p| *p <= 10) {
                let entity: String = chars[i + 1..i + rel].iter().collect();
                let replacement = match entity.as_str() {
                    "amp" => Some("&".to_string()),
                    "lt" => Some("<".to_string()),
                    "gt" => Some(">".to_string()),
                    "quot" => Some("\"".to_string()),
                    "apos" | "#39" | "#039" => Some("'".to_string()),
                    "nbsp" => Some(" ".to_string()),
                    "rsquo" | "#8217" => Some("’".to_string()),
                    "lsquo" | "#8216" => Some("‘".to_string()),
                    "ldquo" | "#8220" => Some("“".to_string()),
                    "rdquo" | "#8221" => Some("”".to_string()),
                    "ndash" | "#8211" => Some("–".to_string()),
                    "mdash" | "#8212" => Some("—".to_string()),
                    "hellip" | "#8230" => Some("…".to_string()),
                    other if other.starts_with("#x") || other.starts_with("#X") => u32::from_str_radix(&other[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| c.to_string()),
                    other if other.starts_with('#') => other[1..]
                        .parse::<u32>()
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| c.to_string()),
                    _ => None,
                };
                if let Some(rep) = replacement {
                    out.push_str(&rep);
                    i += rel + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Remove HTML tags, decode common entities, and collapse whitespace.
pub fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    decode_entities(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Best-effort Content-Length probe that aborts the body after response headers.
pub async fn probe_content_length(
    client: &reqwest::Client,
    url: &str,
    headers: &[(&str, &str)],
) -> u64 {
    let mut req = client
        .get(url)
        .timeout(Duration::from_secs(15))
        .header(reqwest::header::RANGE, "bytes=0-0");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let Ok(resp) = req.send().await else {
        return 0;
    };
    if let Some(range) = resp
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(total) = range.rsplit('/').next().and_then(|v| v.trim().parse::<u64>().ok()) {
            if total > 0 {
                return total;
            }
        }
    }
    resp.headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

pub fn texture_archive_plan() -> ArchivePlan {
    ArchivePlan {
        keep_extensions: [
            "png", "jpg", "jpeg", "webp", "exr", "hdr", "tif", "tiff", "bmp", "psd", "txt",
            "mtlx",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
        keep_archive: false,
        strip_components: 0,
    }
}

pub fn model_archive_plan() -> ArchivePlan {
    ArchivePlan {
        keep_extensions: [
            "glb", "gltf", "bin", "fbx", "obj", "mtl", "blend", "usdz", "usdc", "usda", "stl",
            "ply", "dae", "3ds", "mdl", "png", "jpg", "jpeg", "webp", "tga", "tif", "tiff",
            "bmp", "exr", "hdr", "txt", "mtlx",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
        keep_archive: false,
        strip_components: 0,
    }
}

pub fn normalize_resolution_label(id: &str) -> String {
    let trimmed = id.trim().trim_end_matches(['k', 'K']).trim();
    if let Ok(n) = trimmed.parse::<u32>() {
        return format!("{n}K");
    }
    id.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_relative_paths() {
        assert_eq!(
            sanitize_relative_path("textures\\wood_diff_1k.jpg").unwrap(),
            "textures/wood_diff_1k.jpg"
        );
        assert!(sanitize_relative_path("../evil.bin").is_err());
        assert!(sanitize_relative_path("textures/../../evil.bin").is_err());
        assert!(sanitize_relative_path("/etc/passwd").is_err());
        assert!(sanitize_relative_path("C:\\Windows\\system.ini").is_err());
        assert!(sanitize_relative_path("CON.txt").is_err());
        assert!(sanitize_relative_path("a//b").is_err());
    }

    #[test]
    fn parses_dates_to_unix() {
        assert_eq!(parse_date_to_unix("1970-01-01"), Some(0));
        assert_eq!(parse_date_to_unix("2026-12-19"), Some(1_797_638_400));
        assert_eq!(
            parse_date_to_unix("2015-09-23T20:26:25"),
            Some(1_443_039_985)
        );
        assert_eq!(parse_date_to_unix("not-a-date"), None);
    }

    #[test]
    fn extracts_filename_from_url() {
        assert_eq!(
            filename_from_url("https://cdn.example.com/a/wood_diff_1k.jpg?token=1").unwrap(),
            "wood_diff_1k.jpg"
        );
        assert_eq!(
            filename_from_url("https://cdn.example.com/a/my%20file.gltf").unwrap(),
            "my file.gltf"
        );
    }
}