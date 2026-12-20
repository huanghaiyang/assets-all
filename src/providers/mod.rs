pub mod ambientcg;
pub mod polyhaven;
pub mod polypizza;
pub mod sketchfab;

use crate::models::*;
use anyhow::{bail, Result};
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::Arc;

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
        const ORDER: &[&str] = &["polyhaven", "ambientcg", "polypizza", "sketchfab"];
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