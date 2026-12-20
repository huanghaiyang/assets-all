use crate::config::{unix_now, AppConfig};
use crate::models::*;
use crate::providers::ProviderRegistry;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, Deserialize, Default)]
pub struct CatalogQueryParams {
    pub provider: Option<String>,
    pub kind: Option<String>,
    pub q: Option<String>,
    pub category: Option<String>,
    pub sort: Option<String>,
    pub page: Option<u32>,
    pub page_size: Option<u32>,
    pub refresh: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiskCatalog {
    provider: String,
    kind: AssetKind,
    fetched_at: i64,
    items: Vec<AssetSummary>,
}

#[derive(Debug, Clone)]
struct CachedCatalog {
    provider: String,
    kind: AssetKind,
    fetched_at: i64,
    items: Vec<AssetSummary>,
}

#[derive(Debug, Clone)]
pub struct CatalogSnapshot {
    pub items: Vec<AssetSummary>,
    pub fetched_at: i64,
    pub stale: bool,
    pub warning: Option<String>,
}

pub struct CatalogService {
    providers: Arc<ProviderRegistry>,
    cache_dir: PathBuf,
    config: Arc<RwLock<AppConfig>>,
    memory: RwLock<HashMap<String, CachedCatalog>>,
    fetch_locks: [tokio::sync::Mutex<()>; 2],
}

impl CatalogService {
    pub fn new(
        providers: Arc<ProviderRegistry>,
        cache_dir: PathBuf,
        config: Arc<RwLock<AppConfig>>,
    ) -> Self {
        Self {
            providers,
            cache_dir,
            config,
            memory: RwLock::new(HashMap::new()),
            fetch_locks: [tokio::sync::Mutex::new(()), tokio::sync::Mutex::new(())],
        }
    }

    fn memory_key(provider: &str, kind: AssetKind) -> String {
        format!("{provider}:{}", kind.as_str())
    }

    fn cache_file(&self, provider: &str, kind: AssetKind) -> PathBuf {
        let safe: String = provider
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        self.cache_dir
            .join(format!("catalog_{safe}_{}.json", kind.plural()))
    }

    fn load_disk(&self, provider: &str, kind: AssetKind) -> Option<CachedCatalog> {
        let path = self.cache_file(provider, kind);
        let raw = fs::read_to_string(&path).ok()?;
        let parsed: DiskCatalog = serde_json::from_str(&raw).ok()?;
        Some(CachedCatalog {
            provider: parsed.provider,
            kind: parsed.kind,
            fetched_at: parsed.fetched_at,
            items: parsed.items,
        })
    }

    fn save_disk(&self, entry: &CachedCatalog) -> Result<()> {
        fs::create_dir_all(&self.cache_dir)?;
        let path = self.cache_file(&entry.provider, entry.kind);
        let disk = DiskCatalog {
            provider: entry.provider.clone(),
            kind: entry.kind,
            fetched_at: entry.fetched_at,
            items: entry.items.clone(),
        };
        let raw = serde_json::to_string(&disk)?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, raw).with_context(|| format!("写入缓存文件失败 {}", tmp.display()))?;
        fs::rename(&tmp, &path).with_context(|| format!("替换缓存文件失败 {}", path.display()))?;
        Ok(())
    }

    fn ttl_seconds(&self) -> i64 {
        let hours = self.config.read().unwrap().catalog_cache_hours.clamp(1, 168);
        (hours as i64).saturating_mul(3600)
    }

    fn is_fresh(fetched_at: i64, ttl: i64) -> bool {
        let now = unix_now();
        now >= fetched_at && now - fetched_at < ttl
    }

    /// Fetch a provider catalog, falling back to the cached copy when the network fails.
    pub async fn ensure_catalog(
        &self,
        provider_id: &str,
        kind: AssetKind,
        force: bool,
    ) -> Result<CatalogSnapshot> {
        let provider = self
            .providers
            .get(provider_id)
            .ok_or_else(|| anyhow!("未知来源：{provider_id}"))?;
        let key = Self::memory_key(provider_id, kind);
        let ttl = self.ttl_seconds();

        if !force {
            if let Some(entry) = self.memory.read().unwrap().get(&key).cloned() {
                if Self::is_fresh(entry.fetched_at, ttl) {
                    return Ok(CatalogSnapshot {
                        items: entry.items,
                        fetched_at: entry.fetched_at,
                        stale: false,
                        warning: None,
                    });
                }
            }
        }

        let _guard = self.fetch_locks[kind.slot()].lock().await;

        if !force {
            if let Some(entry) = self.memory.read().unwrap().get(&key).cloned() {
                if Self::is_fresh(entry.fetched_at, ttl) {
                    return Ok(CatalogSnapshot {
                        items: entry.items,
                        fetched_at: entry.fetched_at,
                        stale: false,
                        warning: None,
                    });
                }
            }
        }

        let mut fallback = self.memory.read().unwrap().get(&key).cloned();
        if fallback.is_none() {
            fallback = self.load_disk(provider_id, kind);
            if let Some(entry) = &fallback {
                self.memory.write().unwrap().insert(key.clone(), entry.clone());
            }
        }

        match provider.fetch_catalog(kind).await {
            Ok(items) => {
                let entry = CachedCatalog {
                    provider: provider_id.to_string(),
                    kind,
                    fetched_at: unix_now(),
                    items,
                };
                self.memory.write().unwrap().insert(key, entry.clone());
                if let Err(err) = self.save_disk(&entry) {
                    tracing::warn!("写入目录缓存失败: {err:#}");
                }
                Ok(CatalogSnapshot {
                    items: entry.items,
                    fetched_at: entry.fetched_at,
                    stale: false,
                    warning: None,
                })
            }
            Err(err) => match fallback {
                Some(cached) => Ok(CatalogSnapshot {
                    items: cached.items,
                    fetched_at: cached.fetched_at,
                    stale: true,
                    warning: Some(format!("来源刷新失败，正在使用本地缓存：{err:#}")),
                }),
                None => Err(err.context("加载来源目录失败，且没有可用的本地缓存")),
            },
        }
    }

    /// Read a cached catalog snapshot from memory or disk without touching the
    /// network. Used by the read-only external retrieval API so searches stay
    /// fast even when a remote source (e.g. CGBookcase) is slow.
    pub fn cached_snapshot(&self, provider_id: &str, kind: AssetKind) -> Option<CatalogSnapshot> {
        let key = Self::memory_key(provider_id, kind);
        let ttl = self.ttl_seconds();
        let existing = {
            self.memory.read().unwrap().get(&key).cloned()
        };
        let entry = match existing {
            Some(entry) => entry,
            None => {
                let entry = self.load_disk(provider_id, kind)?;
                self.memory.write().unwrap().insert(key, entry.clone());
                entry
            }
        };
        let stale = !Self::is_fresh(entry.fetched_at, ttl);
        Some(CatalogSnapshot {
            items: entry.items,
            fetched_at: entry.fetched_at,
            stale,
            warning: None,
        })
    }

    pub async fn query(&self, params: &CatalogQueryParams) -> Result<CatalogResponse> {
        let provider_id = params
            .provider
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("polyhaven");
        if self.providers.get(provider_id).is_none() {
            bail!("未知来源：{provider_id}");
        }

        let kind_filter = match params
            .kind
            .as_deref()
            .unwrap_or("all")
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "" | "all" => None,
            "texture" | "textures" => Some(AssetKind::Texture),
            "model" | "models" => Some(AssetKind::Model),
            other => bail!("未知的资源类型：{other}"),
        };
        let refresh = params.refresh.unwrap_or(false);

        let (tex_res, model_res) = tokio::join!(
            self.ensure_catalog(provider_id, AssetKind::Texture, refresh),
            self.ensure_catalog(provider_id, AssetKind::Model, refresh),
        );

        let mut snapshots: Vec<(AssetKind, CatalogSnapshot)> = Vec::new();
        let mut failures: Vec<String> = Vec::new();
        match tex_res {
            Ok(s) => snapshots.push((AssetKind::Texture, s)),
            Err(e) => failures.push(format!("贴图目录加载失败：{e:#}")),
        }
        match model_res {
            Ok(s) => snapshots.push((AssetKind::Model, s)),
            Err(e) => failures.push(format!("模型目录加载失败：{e:#}")),
        }
        if snapshots.is_empty() {
            bail!("{}", failures.join("；"));
        }
        if let Some(requested) = kind_filter {
            if !snapshots.iter().any(|(k, _)| *k == requested) {
                bail!("{}", failures.join("；"));
            }
        }
        if !failures.is_empty() && snapshots.iter().all(|(_, s)| s.items.is_empty()) {
            bail!("{}", failures.join("；"));
        }

        let mut warnings: Vec<String> = Vec::new();
        let mut stale = false;
        let mut fetched_at = 0i64;
        let mut kind_counts = KindCounts::default();
        let mut all: Vec<AssetSummary> = Vec::new();
        for (kind, snap) in snapshots {
            match kind {
                AssetKind::Texture => kind_counts.texture = snap.items.len(),
                AssetKind::Model => kind_counts.model = snap.items.len(),
            }
            fetched_at = fetched_at.max(snap.fetched_at);
            stale |= snap.stale;
            if let Some(w) = snap.warning {
                warnings.push(w);
            }
            all.extend(snap.items);
        }
        warnings.extend(failures);
        if fetched_at == 0 {
            fetched_at = unix_now();
        }

        // Kind filter
        let mut filtered: Vec<AssetSummary> = match kind_filter {
            Some(k) => all.into_iter().filter(|a| a.kind == k).collect(),
            None => all,
        };

        // Search tokens (AND semantics across all tokens)
        let tokens: Vec<String> = params
            .q
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase()
            .split_whitespace()
            .map(ToOwned::to_owned)
            .collect();
        if !tokens.is_empty() {
            filtered.retain(|asset| {
                let haystack = asset_haystack(asset);
                tokens.iter().all(|t| haystack.contains(t))
            });
        }

        // Category facets are computed before applying the category filter.
        let mut counts: HashMap<String, usize> = HashMap::new();
        for asset in &filtered {
            for cat in &asset.categories {
                *counts.entry(cat.to_ascii_lowercase()).or_insert(0) += 1;
            }
        }
        let selected_category = params
            .category
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());
        let selected_count = selected_category
            .as_ref()
            .and_then(|c| counts.get(c).copied());

        let mut categories: Vec<CategoryFacet> = counts
            .into_iter()
            .map(|(name, count)| CategoryFacet { name, count })
            .collect();
        categories.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
        categories.truncate(24);
        if let (Some(selected), Some(count)) = (&selected_category, selected_count) {
            if !categories.iter().any(|c| &c.name == selected) {
                categories.push(CategoryFacet {
                    name: selected.clone(),
                    count,
                });
            }
        }

        if let Some(selected) = &selected_category {
            filtered.retain(|asset| {
                asset
                    .categories
                    .iter()
                    .any(|c| c.eq_ignore_ascii_case(selected))
            });
        }

        // Sort
        match params.sort.as_deref().unwrap_or("popular") {
            "latest" => filtered.sort_by(|a, b| {
                b.date_published
                    .unwrap_or(0)
                    .cmp(&a.date_published.unwrap_or(0))
                    .then_with(|| b.downloads.cmp(&a.downloads))
                    .then_with(|| {
                        a.name
                            .to_ascii_lowercase()
                            .cmp(&b.name.to_ascii_lowercase())
                    })
            }),
            "name" => filtered.sort_by(|a, b| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
                    .then_with(|| b.downloads.cmp(&a.downloads))
            }),
            _ => filtered.sort_by(|a, b| {
                asset_popularity(b)
                    .cmp(&asset_popularity(a))
                    .then_with(|| {
                        a.name
                            .to_ascii_lowercase()
                            .cmp(&b.name.to_ascii_lowercase())
                    })
            }),
        }

        let page = params.page.unwrap_or(1).max(1);
        let page_size = params.page_size.unwrap_or(48).clamp(12, 96);
        let total = filtered.len();
        let total_pages = if total == 0 {
            0
        } else {
            ((total as u64 + page_size as u64 - 1) / page_size as u64) as u32
        };
        let start = (page - 1) as usize * page_size as usize;
        let items = if start >= total {
            Vec::new()
        } else {
            let end = (start + page_size as usize).min(total);
            filtered[start..end].to_vec()
        };

        Ok(CatalogResponse {
            items,
            total,
            page,
            page_size,
            total_pages,
            categories,
            kind_counts,
            fetched_at,
            stale,
            warning: if warnings.is_empty() {
                None
            } else {
                Some(warnings.join("；"))
            },
            provider: provider_id.to_string(),
        })
    }

    pub async fn get_asset(&self, provider_id: &str, asset_id: &str) -> Result<Option<AssetSummary>> {
        if self.providers.get(provider_id).is_none() {
            bail!("未知来源：{provider_id}");
        }
        {
            let memory = self.memory.read().unwrap();
            for kind in [AssetKind::Texture, AssetKind::Model] {
                let key = Self::memory_key(provider_id, kind);
                if let Some(entry) = memory.get(&key) {
                    if let Some(found) = entry.items.iter().find(|a| a.id == asset_id) {
                        return Ok(Some(found.clone()));
                    }
                }
            }
        }

        let (tex_res, model_res) = tokio::join!(
            self.ensure_catalog(provider_id, AssetKind::Texture, false),
            self.ensure_catalog(provider_id, AssetKind::Model, false),
        );
        let mut errors = Vec::new();
        let mut loaded_any = false;
        for res in [tex_res, model_res] {
            match res {
                Ok(snap) => {
                    loaded_any = true;
                    if let Some(found) = snap.items.into_iter().find(|a| a.id == asset_id) {
                        return Ok(Some(found));
                    }
                }
                Err(e) => errors.push(format!("{e:#}")),
            }
        }
        if !loaded_any {
            bail!("{}", errors.join("；"));
        }
        Ok(None)
    }

    async fn overview_inner(&self, provider_id: &str, force: bool) -> Result<CatalogOverview> {
        if self.providers.get(provider_id).is_none() {
            bail!("未知来源：{provider_id}");
        }
        let (tex_res, model_res) = tokio::join!(
            self.ensure_catalog(provider_id, AssetKind::Texture, force),
            self.ensure_catalog(provider_id, AssetKind::Model, force),
        );
        let mut textures = 0usize;
        let mut models = 0usize;
        let mut fetched_at = 0i64;
        let mut stale = false;
        let mut warnings = Vec::new();
        let mut loaded_any = false;
        let mut errors = Vec::new();
        for (kind, res) in [(AssetKind::Texture, tex_res), (AssetKind::Model, model_res)] {
            match res {
                Ok(snap) => {
                    loaded_any = true;
                    match kind {
                        AssetKind::Texture => textures = snap.items.len(),
                        AssetKind::Model => models = snap.items.len(),
                    }
                    fetched_at = fetched_at.max(snap.fetched_at);
                    stale |= snap.stale;
                    if let Some(w) = snap.warning {
                        warnings.push(w);
                    }
                }
                Err(e) => errors.push(format!("{e:#}")),
            }
        }
        if !loaded_any {
            bail!("{}", errors.join("；"));
        }
        if textures == 0 && models == 0 && !errors.is_empty() {
            bail!("{}", errors.join("；"));
        }
        warnings.extend(errors);
        if fetched_at == 0 {
            fetched_at = unix_now();
        }
        Ok(CatalogOverview {
            textures,
            models,
            fetched_at,
            stale,
            warning: if warnings.is_empty() {
                None
            } else {
                Some(warnings.join("；"))
            },
        })
    }

    pub async fn overview(&self, provider_id: &str) -> Result<CatalogOverview> {
        self.overview_inner(provider_id, false).await
    }

    pub async fn refresh(&self, provider_id: &str) -> Result<CatalogOverview> {
        self.overview_inner(provider_id, true).await
    }

    /// Total size (bytes) of all catalog cache files, used by the settings page.
    pub fn cache_files_info(&self) -> (usize, u64) {
        let Ok(entries) = fs::read_dir(&self.cache_dir) else {
            return (0, 0);
        };
        let mut count = 0usize;
        let mut bytes = 0u64;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                if let Ok(meta) = entry.metadata() {
                    if meta.is_file() {
                        count += 1;
                        bytes += meta.len();
                    }
                }
            }
        }
        (count, bytes)
    }
}

fn asset_popularity(asset: &AssetSummary) -> u64 {
    if asset.downloads > 0 {
        asset.downloads
    } else {
        asset.likes.unwrap_or(0)
    }
}

fn asset_haystack(asset: &AssetSummary) -> String {
    let mut parts: Vec<&str> = Vec::with_capacity(
        5 + asset.categories.len() + asset.tags.len() + asset.authors.len(),
    );
    parts.push(&asset.id);
    parts.push(&asset.name);
    parts.push(&asset.description);
    parts.extend(asset.categories.iter().map(String::as_str));
    parts.extend(asset.tags.iter().map(String::as_str));
    parts.extend(asset.authors.iter().map(String::as_str));
    parts.join(" ").to_ascii_lowercase()
}