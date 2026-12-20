use crate::api::AppState;
use crate::catalog::CatalogQueryParams;
use crate::error::{ApiResult, AppError};
use crate::library::{detail_from_record, encode_segment, summary_from_record};
use crate::models::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Query parameters shared by `GET /api/search` and `POST /api/search` (and the
/// MCP `search_assets` / `search_library` tools).
#[derive(Debug, Clone, Deserialize, Default)]
pub struct SearchParams {
    #[serde(default, alias = "query")]
    pub q: Option<String>,
    pub scope: Option<String>,
    pub provider: Option<String>,
    pub kind: Option<String>,
    pub category: Option<String>,
    pub limit: Option<usize>,
    pub page: Option<usize>,
    pub refresh: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchCounts {
    pub catalog: usize,
    pub library: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub query: String,
    pub scope: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    pub page: usize,
    pub limit: usize,
    pub total: usize,
    pub returned: usize,
    pub stale: bool,
    pub counts: SearchCounts,
    pub results: Vec<SearchResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Compact, stable result shape for external programs and LLMs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    /// `catalog` (online source catalog) or `library` (downloaded local asset).
    pub source: String,
    /// Stable id: `provider:asset_id` for catalog hits, local library id for library hits.
    pub id: String,
    pub provider: String,
    pub asset_id: String,
    pub kind: AssetKind,
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub in_library: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub library_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exists: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail_url: Option<String>,
    /// Read-only JSON endpoint with more details about this result.
    pub detail_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetDetailResponse {
    pub asset: AssetSummary,
    pub local_assets: Vec<LocalAssetSummary>,
    pub in_library: bool,
    pub files_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchScope {
    All,
    Catalog,
    Library,
}

impl SearchScope {
    fn parse(raw: Option<&str>) -> ApiResult<Self> {
        match raw
            .unwrap_or("all")
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "" | "all" => Ok(SearchScope::All),
            "catalog" | "online" => Ok(SearchScope::Catalog),
            "library" | "local" => Ok(SearchScope::Library),
            other => Err(AppError::bad_request(format!(
                "未知的检索范围：{other}（可选 all / catalog / library）"
            ))),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            SearchScope::All => "all",
            SearchScope::Catalog => "catalog",
            SearchScope::Library => "library",
        }
    }

    fn includes_catalog(self) -> bool {
        matches!(self, SearchScope::All | SearchScope::Catalog)
    }

    fn includes_library(self) -> bool {
        matches!(self, SearchScope::All | SearchScope::Library)
    }
}

fn parse_kind_filter(raw: Option<&str>) -> ApiResult<Option<AssetKind>> {
    let value = raw.unwrap_or("all").trim().to_ascii_lowercase();
    match value.as_str() {
        "" | "all" => Ok(None),
        other => AssetKind::parse(other)
            .map(Some)
            .ok_or_else(|| AppError::bad_request(format!("未知的资源类型：{other}（可选 all / texture / model）"))),
    }
}

fn parse_provider_filter(raw: Option<&str>, state: &AppState) -> ApiResult<Option<Vec<String>>> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let mut ids: Vec<String> = Vec::new();
    for part in raw.split(',') {
        let id = part.trim().to_ascii_lowercase();
        if id.is_empty() {
            continue;
        }
        if state.providers.get(&id).is_none() {
            return Err(AppError::bad_request(format!(
                "未知来源：{id}（可用来源见 GET /api/providers）"
            )));
        }
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        Ok(None)
    } else {
        Ok(Some(ids))
    }
}

fn snippet(value: &str, max_chars: usize) -> String {
    let cleaned = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.chars().count() <= max_chars {
        return cleaned;
    }
    let mut out: String = cleaned.chars().take(max_chars).collect();
    out.push('…');
    out
}

fn truncate_list(items: &[String], max: usize) -> Vec<String> {
    items.iter().take(max).cloned().collect()
}

fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn query_tokens(q: &str) -> Vec<String> {
    q.to_ascii_lowercase()
        .split_whitespace()
        .filter(|t| !t.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

/// Lexical match score with AND semantics across whitespace-separated tokens.
/// Returns `None` when no token matches. `search_id` is an extra identifier
/// haystack (asset id / local id) that receives a smaller bonus than the name.
fn score_text(
    name: &str,
    search_id: &str,
    description: &str,
    tags: &[String],
    categories: &[String],
    authors: &[String],
    tokens: &[String],
    full_query: &str,
) -> Option<i64> {
    if tokens.is_empty() {
        return Some(0);
    }
    let name_l = name.to_ascii_lowercase();
    let id_l = search_id.to_ascii_lowercase();
    let desc_l = description.to_ascii_lowercase();
    let tags_l: Vec<String> = tags.iter().map(|t| t.to_ascii_lowercase()).collect();
    let cats_l: Vec<String> = categories.iter().map(|c| c.to_ascii_lowercase()).collect();
    let authors_l: Vec<String> = authors.iter().map(|a| a.to_ascii_lowercase()).collect();

    let mut score: i64 = 0;
    if !full_query.is_empty() {
        if name_l == full_query {
            score += 120;
        } else if name_l.starts_with(full_query) {
            score += 60;
        } else if name_l.contains(full_query) {
            score += 40;
        }
        if id_l == full_query {
            score += 50;
        }
        if desc_l.contains(full_query) {
            score += 6;
        }
    }

    let mut all_in_name = true;
    for tok in tokens {
        let mut hit: i64 = 0;
        if name_l == *tok {
            hit += 40;
        } else if name_l
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word == tok.as_str())
        {
            hit += 30;
        } else if name_l.contains(tok.as_str()) {
            hit += 22;
        } else {
            all_in_name = false;
        }
        if id_l.contains(tok.as_str()) {
            hit += 10;
        }
        if tags_l.iter().any(|t| t == tok) {
            hit += 14;
        } else if tags_l.iter().any(|t| t.contains(tok.as_str())) {
            hit += 8;
        }
        if cats_l.iter().any(|c| c == tok) {
            hit += 12;
        } else if cats_l.iter().any(|c| c.contains(tok.as_str())) {
            hit += 6;
        }
        if authors_l.iter().any(|a| a.contains(tok.as_str())) {
            hit += 5;
        }
        if desc_l.contains(tok.as_str()) {
            hit += 3;
        }
        if hit == 0 {
            return None;
        }
        score += hit;
    }
    if all_in_name {
        score += 8;
    }
    Some(score)
}

fn asset_popularity(asset: &AssetSummary) -> u64 {
    if asset.downloads > 0 {
        asset.downloads
    } else {
        asset.likes.unwrap_or(0)
    }
}

fn category_matches(categories: &[String], selected: &Option<String>) -> bool {
    match selected {
        Some(cat) => categories.iter().any(|c| c.eq_ignore_ascii_case(cat)),
        None => true,
    }
}

struct ScoredResult {
    result: SearchResult,
    score: i64,
    popularity: u64,
    downloaded_at: i64,
    is_library: bool,
}

/// Unified read-only search across online source catalogs and the local library.
pub async fn search(state: &AppState, params: &SearchParams) -> ApiResult<SearchResponse> {
    let scope = SearchScope::parse(params.scope.as_deref())?;
    let kind_filter = parse_kind_filter(params.kind.as_deref())?;
    let requested_providers = parse_provider_filter(params.provider.as_deref(), state)?;
    let q = params.q.as_deref().unwrap_or("").trim().to_string();
    let tokens = query_tokens(&q);
    let full_query = q.to_ascii_lowercase();
    let category = params
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    let limit = params.limit.unwrap_or(20).clamp(1, 100);
    let page = params.page.unwrap_or(1).max(1);
    let refresh = params.refresh.unwrap_or(false);

    let all_providers: Vec<ProviderInfo> = state.providers.list();
    let selected_ids: Vec<String> = match &requested_providers {
        Some(ids) => ids.clone(),
        None => all_providers.iter().map(|p| p.id.clone()).collect(),
    };
    let selected_set: HashSet<&str> = selected_ids.iter().map(String::as_str).collect();
    let explicit_single = requested_providers
        .as_ref()
        .map(|ids| ids.len() == 1)
        .unwrap_or(false);

    // Always load local records: used both for library results and to annotate
    // catalog hits with `in_library` / `library_ids`.
    let records = state.db.list_library_records()?;
    let mut library_map: HashMap<String, Vec<String>> = HashMap::new();
    for record in &records {
        library_map
            .entry(format!("{}:{}", record.provider, record.asset_id))
            .or_default()
            .push(record.id.clone());
    }

    let mut ranked: Vec<ScoredResult> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut stale = false;

    if scope.includes_catalog() {
        let mut items: Vec<AssetSummary> = Vec::new();
        let kinds: Vec<AssetKind> = match kind_filter {
            Some(kind) => vec![kind],
            None => vec![AssetKind::Texture, AssetKind::Model],
        };

        if refresh {
            let mut futures = Vec::new();
            for provider_id in &selected_ids {
                for &kind in &kinds {
                    let provider_id = provider_id.clone();
                    let state_ref = state;
                    let q_opt = non_empty(&q);
                    let category_opt = category.clone();
                    futures.push(async move {
                        let result = state_ref
                            .catalogs
                            .query(&CatalogQueryParams {
                                provider: Some(provider_id.clone()),
                                kind: Some(kind.as_str().to_string()),
                                q: q_opt,
                                category: category_opt,
                                sort: Some("popular".to_string()),
                                page: Some(1),
                                page_size: Some(96),
                                refresh: Some(true),
                            })
                            .await;
                        (provider_id, kind, result)
                    });
                }
            }
            let results = futures_util::future::join_all(futures).await;
            for (provider_id, kind, result) in results {
                match result {
                    Ok(resp) => {
                        stale |= resp.stale;
                        if let Some(warning) = resp.warning {
                            warnings.push(format!("{provider_id}：{warning}"));
                        }
                        items.extend(resp.items);
                    }
                    Err(err) => warnings.push(format!(
                        "来源 {provider_id} 的{}目录刷新失败：{err:#}",
                        kind.as_str()
                    )),
                }
            }
        } else {
            let mut missing_providers: Vec<String> = Vec::new();
            for provider_id in &selected_ids {
                let mut found_any = false;
                for &kind in &kinds {
                    if let Some(snapshot) = state.catalogs.cached_snapshot(provider_id, kind) {
                        found_any = true;
                        stale |= snapshot.stale;
                        items.extend(snapshot.items);
                    }
                }
                if found_any {
                    continue;
                }
                if explicit_single {
                    // A caller explicitly asked for one source with no cache yet:
                    // fall through to a live fetch so fresh installs still work.
                    for &kind in &kinds {
                        match state
                            .catalogs
                            .query(&CatalogQueryParams {
                                provider: Some(provider_id.clone()),
                                kind: Some(kind.as_str().to_string()),
                                q: non_empty(&q),
                                category: category.clone(),
                                sort: Some("popular".to_string()),
                                page: Some(1),
                                page_size: Some(96),
                                refresh: Some(false),
                            })
                            .await
                        {
                            Ok(resp) => {
                                stale |= resp.stale;
                                if let Some(warning) = resp.warning {
                                    warnings.push(format!("{provider_id}：{warning}"));
                                }
                                items.extend(resp.items);
                            }
                            Err(err) => warnings.push(format!(
                                "来源 {provider_id} 的{}目录加载失败：{err:#}",
                                kind.as_str()
                            )),
                        }
                    }
                } else {
                    missing_providers.push(provider_id.clone());
                }
            }
            if !missing_providers.is_empty() {
                warnings.push(format!(
                    "以下来源尚无本地目录缓存：{}。请先在工作台刷新目录，或调用 POST /api/cache/refresh，或使用 refresh=true 重新检索",
                    missing_providers.join("、")
                ));
            }
        }

        // Cached catalogs carry all items; live queries are pre-filtered but we
        // run the shared filter/score pass below either way.
        let mut seen: HashSet<String> = HashSet::new();
        for asset in items {
            if !selected_set.contains(asset.provider.as_str()) {
                continue;
            }
            if let Some(kind) = kind_filter {
                if asset.kind != kind {
                    continue;
                }
            }
            if !category_matches(&asset.categories, &category) {
                continue;
            }
            let dedupe_key = format!("{}:{}", asset.provider, asset.id);
            if !seen.insert(dedupe_key.clone()) {
                continue;
            }
            let Some(score) = score_text(
                &asset.name,
                &format!("{} {}", asset.id, asset.provider),
                &asset.description,
                &asset.tags,
                &asset.categories,
                &asset.authors,
                &tokens,
                &full_query,
            ) else {
                continue;
            };

            let library_ids = library_map.get(&dedupe_key).cloned().unwrap_or_default();
            let encoded_provider = encode_segment(&asset.provider);
            let encoded_id = encode_segment(&asset.id);
            let detail_url = format!("/api/assets/{encoded_provider}/{encoded_id}");
            let files_url = format!(
                "/api/assets/{encoded_provider}/{encoded_id}/files?kind={}",
                asset.kind.as_str()
            );
            let result = SearchResult {
                source: "catalog".to_string(),
                id: dedupe_key,
                provider: asset.provider.clone(),
                asset_id: asset.id.clone(),
                kind: asset.kind,
                name: asset.name.clone(),
                description: snippet(&asset.description, 300),
                authors: truncate_list(&asset.authors, 4),
                categories: truncate_list(&asset.categories, 8),
                tags: truncate_list(&asset.tags, 12),
                in_library: !library_ids.is_empty(),
                library_ids,
                library_id: None,
                resolution: None,
                format: None,
                size_bytes: None,
                file_count: None,
                dir_path: None,
                exists: None,
                thumbnail_url: non_empty(&asset.thumbnail_url),
                detail_url,
                files_url: Some(files_url),
            };
            let popularity = asset_popularity(&asset);
            ranked.push(ScoredResult {
                result,
                score,
                popularity,
                downloaded_at: 0,
                is_library: false,
            });
        }
    }

    if scope.includes_library() {
        for record in &records {
            if let Some(ids) = &requested_providers {
                if !ids.contains(&record.provider) {
                    continue;
                }
            }
            if let Some(kind) = kind_filter {
                if record.kind != kind {
                    continue;
                }
            }
            if !category_matches(&record.meta.categories, &category) {
                continue;
            }
            let search_id = format!("{} {} {}", record.id, record.asset_id, record.provider);
            let Some(mut score) = score_text(
                &record.title,
                &search_id,
                &record.meta.description,
                &record.meta.tags,
                &record.meta.categories,
                &record.meta.authors,
                &tokens,
                &full_query,
            ) else {
                continue;
            };
            // Local copies are immediately usable; surface them above equally
            // relevant online catalog hits when scope=all.
            if scope == SearchScope::All {
                score += 5;
            }
            let summary = summary_from_record(record, &state.paths);
            let detail_url = format!("/api/local-assets/{}", encode_segment(&record.id));
            let result = SearchResult {
                source: "library".to_string(),
                id: record.id.clone(),
                provider: record.provider.clone(),
                asset_id: record.asset_id.clone(),
                kind: record.kind,
                name: record.title.clone(),
                description: snippet(&record.meta.description, 300),
                authors: truncate_list(&record.meta.authors, 4),
                categories: truncate_list(&record.meta.categories, 8),
                tags: truncate_list(&record.meta.tags, 12),
                in_library: true,
                library_ids: vec![record.id.clone()],
                library_id: Some(record.id.clone()),
                resolution: Some(record.resolution.clone()),
                format: Some(record.format.clone()),
                size_bytes: Some(record.size_bytes),
                file_count: Some(record.file_count),
                dir_path: Some(summary.dir_path.clone()),
                exists: Some(summary.exists),
                thumbnail_url: summary
                    .cover_url
                    .clone()
                    .or_else(|| non_empty(&summary.thumbnail_url)),
                detail_url,
                files_url: None,
            };
            ranked.push(ScoredResult {
                result,
                score,
                popularity: 0,
                downloaded_at: record.downloaded_at,
                is_library: true,
            });
        }
    }

    let catalog_count = ranked.iter().filter(|r| !r.is_library).count();
    let library_count = ranked.iter().filter(|r| r.is_library).count();

    if stale && !refresh {
        warnings.push("部分来源目录缓存已过期，结果可能不是最新；可使用 refresh=true 刷新后检索".to_string());
    }

    ranked.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.is_library.cmp(&a.is_library))
            .then_with(|| b.popularity.cmp(&a.popularity))
            .then_with(|| b.downloaded_at.cmp(&a.downloaded_at))
            .then_with(|| {
                a.result
                    .name
                    .to_ascii_lowercase()
                    .cmp(&b.result.name.to_ascii_lowercase())
            })
            .then_with(|| a.result.id.cmp(&b.result.id))
    });

    let total = ranked.len();
    let start = (page - 1).saturating_mul(limit);
    let results: Vec<SearchResult> = if start >= total {
        Vec::new()
    } else {
        ranked
            .into_iter()
            .skip(start)
            .take(limit)
            .map(|entry| entry.result)
            .collect()
    };
    let returned = results.len();

    Ok(SearchResponse {
        query: q,
        scope: scope.as_str().to_string(),
        kind: kind_filter
            .map(|k| k.as_str().to_string())
            .unwrap_or_else(|| "all".to_string()),
        provider: requested_providers.map(|ids| ids.join(",")),
        page,
        limit,
        total,
        returned,
        stale,
        counts: SearchCounts {
            catalog: catalog_count,
            library: library_count,
        },
        results,
        warnings,
    })
}

/// Fetch details for one catalog asset plus any local copies already downloaded.
pub async fn get_asset_detail(
    state: &AppState,
    provider_id: &str,
    asset_id: &str,
) -> ApiResult<AssetDetailResponse> {
    let provider_id = provider_id.trim().to_ascii_lowercase();
    let asset_id = asset_id.trim();
    if state.providers.get(&provider_id).is_none() {
        return Err(AppError::not_found(format!("未知来源：{provider_id}")));
    }
    if asset_id.is_empty() {
        return Err(AppError::bad_request("资源 ID 不能为空"));
    }
    let asset = state
        .catalogs
        .get_asset(&provider_id, asset_id)
        .await?
        .ok_or_else(|| AppError::not_found(format!("未找到资源：{asset_id}")))?;

    let records = state.db.list_library_records()?;
    let local_assets: Vec<LocalAssetSummary> = records
        .iter()
        .filter(|r| r.provider == asset.provider && r.asset_id == asset.id)
        .map(|r| summary_from_record(r, &state.paths))
        .collect();
    let encoded_provider = encode_segment(&asset.provider);
    let encoded_id = encode_segment(&asset.id);
    Ok(AssetDetailResponse {
        in_library: !local_assets.is_empty(),
        files_url: format!(
            "/api/assets/{encoded_provider}/{encoded_id}/files?kind={}",
            asset.kind.as_str()
        ),
        asset,
        local_assets,
    })
}

/// Shared file-catalog lookup used by the REST API and the MCP tools.
pub async fn fetch_asset_files(
    state: &AppState,
    provider_id: &str,
    asset_id: &str,
    kind: Option<&str>,
) -> ApiResult<FileCatalog> {
    let provider_id = provider_id.trim().to_ascii_lowercase();
    let asset_id = asset_id.trim();
    let provider = state
        .providers
        .get(&provider_id)
        .ok_or_else(|| AppError::not_found(format!("未知来源：{provider_id}")))?;
    let kind = match kind.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => AssetKind::parse(raw).ok_or_else(|| {
            AppError::bad_request(format!("未知资源类型：{raw}（可选 texture / model）"))
        })?,
        None => state
            .catalogs
            .get_asset(&provider_id, asset_id)
            .await?
            .map(|a| a.kind)
            .ok_or_else(|| AppError::not_found(format!("未找到资源：{asset_id}")))?,
    };
    provider
        .fetch_file_catalog(asset_id, kind)
        .await
        .map_err(|e| AppError::bad_request(format!("读取文件清单失败：{e:#}")))
}

/// Fetch a local asset detail by its stable library id.
pub fn get_local_asset_detail(state: &AppState, id: &str) -> ApiResult<LocalAssetDetail> {
    let record = state
        .db
        .get_library_record(id)?
        .ok_or_else(|| AppError::not_found("本地资产不存在"))?;
    Ok(detail_from_record(&record, &state.paths))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_params_accepts_query_alias() {
        let params: SearchParams = serde_json::from_str(r#"{"query":"brick wall","limit":5}"#).unwrap();
        assert_eq!(params.q.as_deref(), Some("brick wall"));
        assert_eq!(params.limit, Some(5));
    }

    #[test]
    fn score_requires_all_tokens_and_prefers_name() {
        let tokens = query_tokens("brick wall");
        let name_score = score_text(
            "Brick Wall 01",
            "brick_wall_01",
            "red bricks",
            &[],
            &[],
            &[],
            &tokens,
            "brick wall",
        )
        .unwrap();
        let desc_only = score_text(
            "Concrete 01",
            "concrete_01",
            "has a brick pattern and a wall texture",
            &[],
            &[],
            &[],
            &tokens,
            "brick wall",
        )
        .unwrap();
        assert!(name_score > desc_only);
        assert!(score_text(
            "Brick Wall",
            "x",
            "",
            &[],
            &[],
            &[],
            &tokens,
            "brick wall"
        )
        .is_some());
        assert!(score_text(
            "Brick",
            "x",
            "",
            &[],
            &[],
            &[],
            &tokens,
            "brick wall"
        )
        .is_none());
    }

    #[test]
    fn score_matches_tags_categories_authors_and_handles_empty_query() {
        let tags = vec!["Wood".to_string()];
        let categories = vec!["Floor".to_string()];
        let authors = vec!["Alice".to_string()];
        let tokens = query_tokens("wood floor");
        let score = score_text(
            "Oak 01",
            "oak_01",
            "planks",
            &tags,
            &categories,
            &authors,
            &tokens,
            "wood floor",
        );
        assert!(score.is_some(), "tag + category should satisfy AND tokens");
        assert!(score_text(
            "Oak 01",
            "oak_01",
            "planks",
            &tags,
            &categories,
            &authors,
            &query_tokens("wood missing"),
            "wood missing",
        )
        .is_none());
        assert!(score_text(
            "Oak 01",
            "oak_01",
            "planks",
            &tags,
            &categories,
            &authors,
            &query_tokens("alice"),
            "alice",
        )
        .is_some());
        assert_eq!(score_text("Anything", "x", "", &[], &[], &[], &[], ""), Some(0));
    }

    #[test]
    fn snippet_truncates_on_char_boundaries() {
        let text = "  砖墙   贴图\n带法线  ";
        assert_eq!(snippet(text, 100), "砖墙 贴图 带法线");
        assert_eq!(snippet("abcdefghij", 5), "abcde…");
    }

    #[test]
    fn scope_and_kind_parsers_validate_inputs() {
        assert_eq!(SearchScope::parse(None).unwrap(), SearchScope::All);
        assert_eq!(
            SearchScope::parse(Some("local")).unwrap(),
            SearchScope::Library
        );
        assert!(SearchScope::parse(Some("bad")).is_err());
        assert_eq!(parse_kind_filter(Some("textures")).unwrap(), Some(AssetKind::Texture));
        assert_eq!(parse_kind_filter(Some("model")).unwrap(), Some(AssetKind::Model));
        assert_eq!(parse_kind_filter(Some("all")).unwrap(), None);
        assert!(parse_kind_filter(Some("mesh")).is_err());
    }
}