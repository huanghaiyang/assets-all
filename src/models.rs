use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    #[default]
    Texture,
    Model,
}

impl AssetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AssetKind::Texture => "texture",
            AssetKind::Model => "model",
        }
    }

    pub fn plural(self) -> &'static str {
        match self {
            AssetKind::Texture => "textures",
            AssetKind::Model => "models",
        }
    }

    pub fn slot(self) -> usize {
        match self {
            AssetKind::Texture => 0,
            AssetKind::Model => 1,
        }
    }

    pub fn parse(input: &str) -> Option<Self> {
        match input.trim().to_ascii_lowercase().as_str() {
            "texture" | "textures" => Some(AssetKind::Texture),
            "model" | "models" => Some(AssetKind::Model),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderInfo {
    pub id: String,
    pub name: String,
    pub short_name: String,
    pub description: String,
    pub homepage: String,
    pub license: String,
    pub license_url: String,
    pub kinds: Vec<AssetKind>,
    pub status: String,
    pub features: Vec<String>,
    /// Whether full functionality (catalog or download) requires a user credential.
    #[serde(default)]
    pub requires_auth: bool,
    /// Whether a credential is currently available via config or environment.
    #[serde(default)]
    pub auth_configured: bool,
    /// Human readable note explaining how to configure the credential.
    #[serde(default)]
    pub auth_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AssetSummary {
    pub id: String,
    pub provider: String,
    pub kind: AssetKind,
    pub name: String,
    pub description: String,
    pub thumbnail_url: String,
    pub categories: Vec<String>,
    pub tags: Vec<String>,
    pub authors: Vec<String>,
    pub downloads: u64,
    pub max_resolution: Vec<u32>,
    pub dimensions: Vec<f64>,
    pub polycount: Option<u64>,
    pub date_published: Option<i64>,
    /// Per-asset license label when the source mixes licenses (e.g. Poly Pizza).
    #[serde(default)]
    pub license: Option<String>,
    /// Like count for community sites such as Sketchfab.
    #[serde(default)]
    pub likes: Option<u64>,
    /// View count for community sites such as Sketchfab.
    #[serde(default)]
    pub views: Option<u64>,
    #[serde(default)]
    pub attributes: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileCatalog {
    pub asset_id: String,
    pub provider: String,
    pub kind: AssetKind,
    pub resolutions: Vec<ResolutionFiles>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolutionFiles {
    pub id: String,
    pub label: String,
    pub groups: Vec<FileGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileGroup {
    pub id: String,
    pub label: String,
    pub recommended: bool,
    pub formats: Vec<FileFormatOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileFormatOption {
    pub id: String,
    pub label: String,
    pub size: u64,
    pub file_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveRequest {
    pub asset_id: String,
    pub kind: AssetKind,
    pub resolution: String,
    pub format: String,
    #[serde(default)]
    pub groups: Vec<String>,
}

/// Instructions for expanding a downloaded archive (zip) inside the staging directory.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ArchivePlan {
    /// Lower-case file extensions to keep (without dot). Empty keeps every safe file.
    #[serde(default)]
    pub keep_extensions: Vec<String>,
    /// Keep the original archive after successful extraction.
    #[serde(default)]
    pub keep_archive: bool,
    /// Number of leading path components to strip from archive entries.
    #[serde(default)]
    pub strip_components: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedFile {
    /// Path relative to the asset's download directory.
    pub rel_path: String,
    pub url: String,
    pub size: u64,
    pub md5: String,
    pub group: String,
    /// Expand this file as an archive after download.
    #[serde(default)]
    pub archive: Option<ArchivePlan>,
    /// Non-secret credential reference resolved at download time (e.g. "polypizza").
    #[serde(default)]
    pub auth: Option<String>,
    /// Optional HTTP Referer header required by some CDN hotlink protections.
    #[serde(default)]
    pub referer: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedDownload {
    pub kind: AssetKind,
    pub resolution: String,
    pub format: String,
    pub groups: Vec<String>,
    pub files: Vec<ResolvedFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobSpec {
    pub asset: AssetSummary,
    pub resolution: String,
    pub format: String,
    pub groups: Vec<String>,
    /// Destination directory relative to the library root.
    pub dest_rel: String,
    /// Stable identity of the local asset: provider:asset_id:resolution:format
    pub local_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobFile {
    pub rel_path: String,
    pub url: String,
    pub size: u64,
    pub md5: String,
    pub group: String,
    pub status: String,
    pub error: Option<String>,
    #[serde(default)]
    pub archive: Option<ArchivePlan>,
    #[serde(default)]
    pub auth: Option<String>,
    #[serde(default)]
    pub referer: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadJob {
    pub id: String,
    pub spec: JobSpec,
    pub status: String,
    pub error: Option<String>,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub total_files: usize,
    pub completed_files: usize,
    pub current_file: Option<String>,
    #[serde(default)]
    pub speed_bps: u64,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    pub files: Vec<JobFile>,
}

impl DownloadJob {
    pub fn is_active(&self) -> bool {
        matches!(
            self.status.as_str(),
            "queued" | "running" | "verifying"
        )
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateDownloadRequest {
    #[serde(default = "default_provider")]
    pub provider: String,
    pub asset_id: String,
    pub resolution: String,
    pub format: String,
    #[serde(default)]
    pub groups: Vec<String>,
}

fn default_provider() -> String {
    "polyhaven".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredLocalFile {
    pub rel_path: String,
    pub size: u64,
    pub md5: String,
    pub group: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalFileView {
    pub rel_path: String,
    pub size: u64,
    pub md5: String,
    pub group: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalAssetSummary {
    pub id: String,
    pub provider: String,
    pub asset_id: String,
    pub title: String,
    pub kind: AssetKind,
    pub resolution: String,
    pub format: String,
    pub groups: Vec<String>,
    pub size_bytes: u64,
    pub file_count: usize,
    pub has_cover: bool,
    pub cover_url: Option<String>,
    pub thumbnail_url: String,
    pub authors: Vec<String>,
    pub categories: Vec<String>,
    pub tags: Vec<String>,
    pub downloaded_at: i64,
    pub updated_at: i64,
    pub dir_path: String,
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalAssetDetail {
    #[serde(flatten)]
    pub summary: LocalAssetSummary,
    pub description: String,
    pub dimensions: Vec<f64>,
    pub polycount: Option<u64>,
    pub max_resolution: Vec<u32>,
    pub files: Vec<LocalFileView>,
    pub meta: AssetSummary,
}

/// Internal persisted record for a downloaded local asset.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalAssetRecord {
    pub id: String,
    pub provider: String,
    pub asset_id: String,
    pub title: String,
    pub kind: AssetKind,
    pub resolution: String,
    pub format: String,
    pub dest_rel: String,
    pub size_bytes: u64,
    pub file_count: usize,
    pub cover_file: Option<String>,
    pub meta: AssetSummary,
    pub files: Vec<StoredLocalFile>,
    pub groups: Vec<String>,
    pub downloaded_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryFacet {
    pub name: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KindCounts {
    pub texture: usize,
    pub model: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogResponse {
    pub items: Vec<AssetSummary>,
    pub total: usize,
    pub page: u32,
    pub page_size: u32,
    pub total_pages: u32,
    pub categories: Vec<CategoryFacet>,
    pub kind_counts: KindCounts,
    pub fetched_at: i64,
    pub stale: bool,
    pub warning: Option<String>,
    pub provider: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogOverview {
    pub textures: usize,
    pub models: usize,
    pub fetched_at: i64,
    pub stale: bool,
    pub warning: Option<String>,
}