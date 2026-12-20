pub mod polyhaven;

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
        let mut items: Vec<ProviderInfo> = self.providers.values().map(|p| p.info()).collect();
        items.sort_by(|a, b| a.name.cmp(&b.name));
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