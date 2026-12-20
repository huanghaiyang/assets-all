use crate::catalog::{CatalogQueryParams, CatalogService};
use crate::config::{save_config, unix_now, AppConfig, Paths};
use crate::db::Db;
use crate::downloads::JobManager;
use crate::error::{ApiResult, AppError};
use crate::library::{
    asset_dir, content_type_for, detail_from_record, open_path_in_file_manager,
    summary_from_record,
};
use crate::models::*;
use crate::providers::polyhaven::PolyHavenProvider;
use crate::providers::{sanitize_relative_path, ProviderRegistry};
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

#[derive(Clone)]
pub struct AppState {
    pub paths: Paths,
    pub config: Arc<RwLock<AppConfig>>,
    pub db: Arc<Db>,
    pub providers: Arc<ProviderRegistry>,
    pub catalogs: Arc<CatalogService>,
    pub jobs: Arc<JobManager>,
}

/// Build the shared application state: database, provider registry, HTTP clients,
/// catalog service and download job manager.
pub fn build_state(paths: Paths, config: AppConfig) -> anyhow::Result<AppState> {
    paths.ensure_runtime_dirs()?;

    let user_agent = format!(
        "PolyForge/{} (local PBR asset manager)",
        env!("CARGO_PKG_VERSION")
    );
    let api_client = reqwest::Client::builder()
        .user_agent(&user_agent)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .build()?;
    let download_client = reqwest::Client::builder()
        .user_agent(&user_agent)
        .connect_timeout(Duration::from_secs(20))
        .build()?;

    let db = Arc::new(Db::open(&paths.db_path)?);
    let recovered = db.recover_interrupted_jobs(unix_now())?;
    if recovered > 0 {
        tracing::warn!("{recovered} 个未完成任务在启动时被标记为中断");
    }

    let mut registry = ProviderRegistry::new();
    registry.register(Arc::new(PolyHavenProvider::new(api_client.clone())));
    let providers = Arc::new(registry);

    let max_concurrency = config.max_concurrent_downloads.clamp(1, 6);
    let config = Arc::new(RwLock::new(config.normalized()));
    let catalogs = Arc::new(CatalogService::new(
        Arc::clone(&providers),
        paths.cache_dir.clone(),
        Arc::clone(&config),
    ));
    let jobs = Arc::new(JobManager::new(
        Arc::clone(&db),
        paths.clone(),
        api_client,
        download_client,
        max_concurrency,
    ));

    Ok(AppState {
        paths,
        config,
        db,
        providers,
        catalogs,
        jobs,
    })
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/overview", get(overview))
        .route("/api/providers", get(list_providers))
        .route("/api/catalog", get(get_catalog))
        .route("/api/cache/refresh", post(refresh_cache))
        .route("/api/providers/{provider}/assets/{id}/files", get(get_asset_files))
        .route("/api/downloads", get(list_downloads).post(create_download))
        .route("/api/downloads/clear-finished", post(clear_finished_downloads))
        .route("/api/downloads/{id}", get(get_download).delete(delete_download))
        .route("/api/downloads/{id}/cancel", post(cancel_download))
        .route("/api/downloads/{id}/retry", post(retry_download))
        .route("/api/library", get(list_library))
        .route("/api/library/export", get(export_library))
        .route("/api/library/verify", post(verify_library))
        .route("/api/library/{id}", get(get_library_asset).delete(delete_library_asset))
        .route("/api/library/{id}/cover", get(library_cover))
        .route("/api/library/{id}/open", post(open_library_folder))
        .route("/api/library/{id}/raw/{*path}", get(library_raw))
        .route("/api/settings", get(get_settings).patch(patch_settings))
        .route("/api/system/open", post(open_system_dir))
        .fallback(static_handler)
        .with_state(state)
}

// ---------------------------------------------------------------------------
// Basic / providers / catalog
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    name: &'static str,
    version: &'static str,
    pid: u32,
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        name: "PolyForge",
        version: env!("CARGO_PKG_VERSION"),
        pid: std::process::id(),
    })
}

#[derive(Serialize)]
struct LibraryStats {
    count: usize,
    bytes: u64,
    textures: usize,
    models: usize,
}

#[derive(Serialize)]
struct JobsStats {
    active: usize,
    total: usize,
}

#[derive(Serialize)]
struct OverviewResponse {
    catalog: CatalogOverview,
    library: LibraryStats,
    jobs: JobsStats,
    max_concurrent_downloads: usize,
    app_name: &'static str,
    version: &'static str,
}

async fn build_overview(state: &AppState) -> ApiResult<OverviewResponse> {
    let catalog = state.catalogs.overview("polyhaven").await?;
    let records = state.db.list_library_records()?;
    let bytes: u64 = records.iter().map(|r| r.size_bytes).sum();
    let textures = records
        .iter()
        .filter(|r| r.kind == AssetKind::Texture)
        .count();
    let models = records.len().saturating_sub(textures);
    let jobs = state.db.list_jobs(300)?;
    let active = jobs.iter().filter(|j| j.is_active()).count();
    let max_concurrent_downloads = state
        .config
        .read()
        .map(|c| c.max_concurrent_downloads)
        .unwrap_or(2);
    Ok(OverviewResponse {
        catalog,
        library: LibraryStats {
            count: records.len(),
            bytes,
            textures,
            models,
        },
        jobs: JobsStats {
            active,
            total: jobs.len(),
        },
        max_concurrent_downloads,
        app_name: "PolyForge",
        version: env!("CARGO_PKG_VERSION"),
    })
}

async fn overview(State(state): State<AppState>) -> ApiResult<Json<OverviewResponse>> {
    Ok(Json(build_overview(&state).await?))
}

#[derive(Serialize)]
struct RoadmapProvider {
    id: &'static str,
    name: &'static str,
    homepage: &'static str,
    license: &'static str,
    description: &'static str,
    note: &'static str,
    status: &'static str,
    kinds: Vec<&'static str>,
}

#[derive(Serialize)]
struct ProvidersResponse {
    active: Vec<ProviderInfo>,
    roadmap: Vec<RoadmapProvider>,
}

async fn list_providers(State(state): State<AppState>) -> Json<ProvidersResponse> {
    let roadmap = vec![
        RoadmapProvider {
            id: "ambientcg",
            name: "ambientCG",
            homepage: "https://ambientcg.com/",
            license: "CC0 1.0",
            description: "高质量的 CC0 PBR 材质库，覆盖数千种常用表面材质与部分 3D 资产。",
            note: "实现 AssetProvider 适配器并解析其下载清单即可复用下载队列与本地库。",
            status: "planned",
            kinds: vec!["贴图"],
        },
        RoadmapProvider {
            id: "polypizza",
            name: "Poly Pizza",
            homepage: "https://poly.pizza/",
            license: "CC0 / CC-BY 3.0",
            description: "低多边形 3D 模型聚合站，适合原型制作与风格化场景。",
            note: "接入时需按模型筛选许可类型，并把 CC-BY 署名写入资产元数据。",
            status: "planned",
            kinds: vec!["模型"],
        },
        RoadmapProvider {
            id: "sketchfab",
            name: "Sketchfab",
            homepage: "https://sketchfab.com/",
            license: "多许可（需筛选）",
            description: "大型 3D 模型社区，支持 glTF 下载与在线预览。",
            note: "需要 OAuth 授权、许可筛选与限流策略，计划作为可选来源接入。",
            status: "planned",
            kinds: vec!["模型"],
        },
    ];
    Json(ProvidersResponse {
        active: state.providers.list(),
        roadmap,
    })
}

async fn get_catalog(
    State(state): State<AppState>,
    Query(params): Query<CatalogQueryParams>,
) -> ApiResult<Json<CatalogResponse>> {
    Ok(Json(state.catalogs.query(&params).await?))
}

async fn refresh_cache(State(state): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let overview = state.catalogs.refresh("polyhaven").await?;
    Ok(Json(json!({ "ok": true, "catalog": overview })))
}

#[derive(Deserialize, Default)]
struct AssetFilesQuery {
    kind: Option<String>,
}

async fn get_asset_files(
    State(state): State<AppState>,
    Path((provider_id, asset_id)): Path<(String, String)>,
    Query(query): Query<AssetFilesQuery>,
) -> ApiResult<Json<FileCatalog>> {
    let provider = state
        .providers
        .get(&provider_id)
        .ok_or_else(|| AppError::not_found(format!("未知来源：{provider_id}")))?;
    let kind = match query.kind.as_deref().and_then(AssetKind::parse) {
        Some(k) => k,
        None => state
            .catalogs
            .get_asset(&provider_id, &asset_id)
            .await?
            .map(|a| a.kind)
            .ok_or_else(|| AppError::not_found(format!("未找到资源：{asset_id}")))?,
    };
    let catalog = provider
        .fetch_file_catalog(&asset_id, kind)
        .await
        .map_err(|e| AppError::bad_request(format!("读取文件清单失败：{e:#}")))?;
    Ok(Json(catalog))
}

// ---------------------------------------------------------------------------
// Downloads
// ---------------------------------------------------------------------------

fn is_safe_key(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

async fn create_download_internal(
    state: &AppState,
    req: CreateDownloadRequest,
) -> ApiResult<DownloadJob> {
    let provider_id = req.provider.trim();
    if provider_id.is_empty() {
        return Err(AppError::bad_request("来源不能为空"));
    }
    let provider = state
        .providers
        .get(provider_id)
        .ok_or_else(|| AppError::not_found(format!("未知来源：{provider_id}")))?;

    let asset_id = req.asset_id.trim();
    if !is_safe_key(asset_id) {
        return Err(AppError::bad_request("资源 ID 非法"));
    }
    let resolution_in = req.resolution.trim().to_ascii_lowercase();
    let format_in = req.format.trim().to_ascii_lowercase();
    if !is_safe_key(&resolution_in) || !is_safe_key(&format_in) {
        return Err(AppError::bad_request("分辨率或格式参数非法"));
    }

    let asset = state
        .catalogs
        .get_asset(provider_id, asset_id)
        .await?
        .ok_or_else(|| AppError::not_found(format!("未找到资源：{asset_id}")))?;

    let resolved = provider
        .resolve_download(&ResolveRequest {
            asset_id: asset_id.to_string(),
            kind: asset.kind,
            resolution: resolution_in,
            format: format_in,
            groups: req.groups,
        })
        .await
        .map_err(|e| AppError::bad_request(format!("无法解析下载配置：{e:#}")))?;

    let ResolvedDownload {
        resolution,
        format,
        groups,
        files: resolved_files,
        ..
    } = resolved;
    if resolved_files.is_empty() {
        return Err(AppError::bad_request("没有可下载的文件"));
    }

    let dest_rel = format!(
        "{}/{}/{}/{}_{}",
        provider_id,
        asset.kind.plural(),
        asset.id,
        resolution,
        format
    );
    let local_id = format!("{provider_id}:{}:{resolution}:{format}", asset.id);

    let existing_jobs = state.db.list_jobs(400)?;
    if existing_jobs
        .iter()
        .any(|j| j.is_active() && j.spec.local_id == local_id)
    {
        return Err(AppError::conflict(
            "相同配置的任务已在下载队列中，请等待完成或先取消该任务",
        ));
    }

    let total_bytes: u64 = resolved_files.iter().map(|f| f.size).sum();
    let files: Vec<JobFile> = resolved_files
        .into_iter()
        .map(|f| JobFile {
            rel_path: f.rel_path,
            url: f.url,
            size: f.size,
            md5: f.md5,
            group: f.group,
            status: "pending".to_string(),
            error: None,
        })
        .collect();

    let job_id = uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(12)
        .collect::<String>();
    let job = DownloadJob {
        id: job_id,
        spec: JobSpec {
            asset,
            resolution,
            format,
            groups,
            dest_rel,
            local_id,
        },
        status: "queued".to_string(),
        error: None,
        total_bytes,
        downloaded_bytes: 0,
        total_files: files.len(),
        completed_files: 0,
        current_file: None,
        speed_bps: 0,
        created_at: unix_now(),
        started_at: None,
        finished_at: None,
        files,
    };

    state.jobs.enqueue(job.clone())?;
    Ok(job)
}

async fn create_download(
    State(state): State<AppState>,
    Json(req): Json<CreateDownloadRequest>,
) -> ApiResult<Json<DownloadJob>> {
    let job = create_download_internal(&state, req).await?;
    Ok(Json(job))
}

async fn list_downloads(State(state): State<AppState>) -> ApiResult<Json<Vec<DownloadJob>>> {
    Ok(Json(state.jobs.list_views(100)?))
}

async fn get_download(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<DownloadJob>> {
    let job = state
        .jobs
        .get_view(&id)?
        .ok_or_else(|| AppError::not_found("下载任务不存在"))?;
    Ok(Json(job))
}

async fn cancel_download(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<DownloadJob>> {
    let job = state
        .db
        .get_job(&id)?
        .ok_or_else(|| AppError::not_found("下载任务不存在"))?;
    if !job.is_active() {
        return Err(AppError::conflict("任务已经结束，无需取消"));
    }
    if job.status == "verifying" {
        return Err(AppError::conflict("文件已下载完成，正在校验并归档，请稍候片刻"));
    }
    if !state.jobs.cancel(&id) {
        return Err(AppError::conflict("任务已不在运行，请刷新队列后重试或删除"));
    }
    let view = state.jobs.get_view(&id)?.unwrap_or(job);
    Ok(Json(view))
}

async fn retry_download(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<DownloadJob>> {
    let old = state
        .db
        .get_job(&id)?
        .ok_or_else(|| AppError::not_found("下载任务不存在"))?;
    if !matches!(old.status.as_str(), "failed" | "cancelled") {
        return Err(AppError::conflict("仅失败或已取消的任务可以重试"));
    }
    let req = CreateDownloadRequest {
        provider: old.spec.asset.provider.clone(),
        asset_id: old.spec.asset.id.clone(),
        resolution: old.spec.resolution.clone(),
        format: old.spec.format.clone(),
        groups: old.spec.groups.clone(),
    };
    let new_job = create_download_internal(&state, req).await?;
    let _ = state.db.delete_job(&id);
    state.jobs.cleanup_job_dir(&id);
    Ok(Json(new_job))
}

async fn delete_download(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let job = state
        .db
        .get_job(&id)?
        .ok_or_else(|| AppError::not_found("下载任务不存在"))?;
    if job.is_active() {
        return Err(AppError::conflict("任务仍在进行中，请先取消任务"));
    }
    state.db.delete_job(&id)?;
    state.jobs.cleanup_job_dir(&id);
    Ok(Json(json!({ "deleted": true })))
}

async fn clear_finished_downloads(
    State(state): State<AppState>,
) -> ApiResult<Json<serde_json::Value>> {
    let deleted = state.db.delete_terminal_jobs()?;
    Ok(Json(json!({ "deleted": deleted })))
}

// ---------------------------------------------------------------------------
// Library
// ---------------------------------------------------------------------------

#[derive(Deserialize, Default)]
struct LibraryParams {
    q: Option<String>,
    kind: Option<String>,
    sort: Option<String>,
    provider: Option<String>,
}

async fn list_library(
    State(state): State<AppState>,
    Query(params): Query<LibraryParams>,
) -> ApiResult<Json<Vec<LocalAssetSummary>>> {
    let records = state.db.list_library_records()?;
    let mut summaries: Vec<LocalAssetSummary> = records
        .iter()
        .map(|r| summary_from_record(r, &state.paths))
        .collect();

    if let Some(kind_raw) = params.kind.as_deref() {
        match kind_raw.trim().to_ascii_lowercase().as_str() {
            "" | "all" => {}
            "texture" | "textures" => summaries.retain(|a| a.kind == AssetKind::Texture),
            "model" | "models" => summaries.retain(|a| a.kind == AssetKind::Model),
            other => return Err(AppError::bad_request(format!("未知资源类型：{other}"))),
        }
    }
    if let Some(provider) = params.provider.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        summaries.retain(|a| a.provider == provider);
    }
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
        summaries.retain(|a| {
            let mut hay = format!("{} {} {}", a.title, a.asset_id, a.id).to_ascii_lowercase();
            for extra in a.tags.iter().chain(a.categories.iter()).chain(a.authors.iter()) {
                hay.push(' ');
                hay.push_str(&extra.to_ascii_lowercase());
            }
            tokens.iter().all(|t| hay.contains(t))
        });
    }

    match params.sort.as_deref().unwrap_or("recent") {
        "name" => summaries.sort_by(|a, b| {
            a.title
                .to_ascii_lowercase()
                .cmp(&b.title.to_ascii_lowercase())
                .then_with(|| b.downloaded_at.cmp(&a.downloaded_at))
        }),
        "size" => summaries.sort_by(|a, b| {
            b.size_bytes
                .cmp(&a.size_bytes)
                .then_with(|| b.downloaded_at.cmp(&a.downloaded_at))
        }),
        _ => summaries.sort_by(|a, b| {
            b.downloaded_at
                .cmp(&a.downloaded_at)
                .then_with(|| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase()))
        }),
    }

    Ok(Json(summaries))
}

async fn get_library_asset(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<LocalAssetDetail>> {
    let record = state
        .db
        .get_library_record(&id)?
        .ok_or_else(|| AppError::not_found("本地资产不存在"))?;
    Ok(Json(detail_from_record(&record, &state.paths)))
}

async fn library_cover(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let record = state
        .db
        .get_library_record(&id)?
        .ok_or_else(|| AppError::not_found("本地资产不存在"))?;
    let cover_name = record
        .cover_file
        .clone()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::not_found("该资产没有本地封面"))?;
    let safe_name = sanitize_relative_path(&cover_name)
        .map_err(|_| AppError::not_found("封面文件不可用"))?;
    let path = asset_dir(&state.paths, &record).join(&safe_name);
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| AppError::not_found("封面文件不可用"))?;
    let content_type = content_type_for(&path);
    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&content_type)
            .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=600"));
    Ok(response)
}

async fn library_raw(
    State(state): State<AppState>,
    Path((id, raw_path)): Path<(String, String)>,
) -> ApiResult<Response> {
    let record = state
        .db
        .get_library_record(&id)?
        .ok_or_else(|| AppError::not_found("本地资产不存在"))?;
    let raw_path = raw_path.trim_start_matches('/');
    let safe_path = sanitize_relative_path(raw_path)
        .map_err(|_| AppError::bad_request("非法文件路径"))?;
    let dir = asset_dir(&state.paths, &record);
    let canonical_dir = tokio::fs::canonicalize(&dir)
        .await
        .map_err(|_| AppError::not_found("本地资产目录不存在"))?;
    let target = dir.join(&safe_path);
    let canonical_target = tokio::fs::canonicalize(&target)
        .await
        .map_err(|_| AppError::not_found("文件不存在"))?;
    if !canonical_target.starts_with(&canonical_dir) {
        return Err(AppError::bad_request("非法文件路径"));
    }
    let meta = tokio::fs::metadata(&canonical_target)
        .await
        .map_err(|_| AppError::not_found("文件不存在"))?;
    if !meta.is_file() {
        return Err(AppError::not_found("文件不存在"));
    }
    let bytes = tokio::fs::read(&canonical_target).await?;
    let content_type = content_type_for(&canonical_target);
    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&content_type)
            .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

async fn open_library_folder(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let record = state
        .db
        .get_library_record(&id)?
        .ok_or_else(|| AppError::not_found("本地资产不存在"))?;
    let dir = asset_dir(&state.paths, &record);
    if !dir.is_dir() {
        return Err(AppError::not_found("本地资产目录不存在，可能已被移动或删除"));
    }
    open_path_in_file_manager(&dir)?;
    Ok(Json(json!({ "ok": true, "path": dir.display().to_string() })))
}

async fn delete_library_asset(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let record = state
        .db
        .get_library_record(&id)?
        .ok_or_else(|| AppError::not_found("本地资产不存在"))?;

    let active_dup = state
        .db
        .list_jobs(400)?
        .iter()
        .any(|j| j.is_active() && j.spec.local_id == id);
    if active_dup {
        return Err(AppError::conflict("该资产正在重新下载，请先取消对应任务"));
    }

    let safe_dest = sanitize_relative_path(&record.dest_rel)
        .map_err(|_| AppError::internal("资产目录记录异常"))?;
    let dir = state.paths.library_root.join(safe_dest);
    if dir.exists() {
        tokio::fs::remove_dir_all(&dir)
            .await
            .map_err(|e| AppError::internal(format!("删除本地文件失败：{e}")))?;
    }
    state.db.delete_library_record(&id)?;
    Ok(Json(json!({ "deleted": true })))
}

#[derive(Serialize)]
struct SizeMismatch {
    path: String,
    expected: u64,
    actual: u64,
}

#[derive(Serialize)]
struct VerifyIssue {
    id: String,
    title: String,
    kind: AssetKind,
    problem: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    missing: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    size_mismatch: Vec<SizeMismatch>,
}

#[derive(Serialize)]
struct VerifyReport {
    checked_assets: usize,
    checked_files: usize,
    healthy_assets: usize,
    issues: Vec<VerifyIssue>,
    checked_at: i64,
}

async fn verify_library(State(state): State<AppState>) -> ApiResult<Json<VerifyReport>> {
    let records = state.db.list_library_records()?;
    let mut checked_files = 0usize;
    let mut healthy_assets = 0usize;
    let mut issues = Vec::new();

    for record in &records {
        let dir = asset_dir(&state.paths, record);
        let mut missing = Vec::new();
        let mut mismatches = Vec::new();
        let dir_exists = dir.is_dir();
        for file in &record.files {
            checked_files += 1;
            if !dir_exists {
                missing.push(file.rel_path.clone());
                continue;
            }
            let rel = match sanitize_relative_path(&file.rel_path) {
                Ok(p) => p,
                Err(_) => {
                    missing.push(file.rel_path.clone());
                    continue;
                }
            };
            match tokio::fs::metadata(dir.join(&rel)).await {
                Ok(meta) if meta.is_file() => {
                    let actual = meta.len();
                    if actual != file.size {
                        mismatches.push(SizeMismatch {
                            path: file.rel_path.clone(),
                            expected: file.size,
                            actual,
                        });
                    }
                }
                _ => missing.push(file.rel_path.clone()),
            }
        }
        if missing.is_empty() && mismatches.is_empty() {
            healthy_assets += 1;
        } else {
            let problem = if !dir_exists {
                "missing_dir"
            } else if !missing.is_empty() && !mismatches.is_empty() {
                "missing_and_size_mismatch"
            } else if !missing.is_empty() {
                "missing_files"
            } else {
                "size_mismatch"
            };
            issues.push(VerifyIssue {
                id: record.id.clone(),
                title: record.title.clone(),
                kind: record.kind,
                problem: problem.to_string(),
                missing,
                size_mismatch: mismatches,
            });
        }
    }

    Ok(Json(VerifyReport {
        checked_assets: records.len(),
        checked_files,
        healthy_assets,
        issues,
        checked_at: unix_now(),
    }))
}

async fn export_library(State(state): State<AppState>) -> ApiResult<Response> {
    let records = state.db.list_library_records()?;
    let assets: Vec<LocalAssetDetail> = records
        .iter()
        .map(|r| detail_from_record(r, &state.paths))
        .collect();
    let payload = json!({
        "schema_version": 1,
        "generator": "PolyForge",
        "version": env!("CARGO_PKG_VERSION"),
        "exported_at": unix_now(),
        "library_root": state.paths.library_root.display().to_string(),
        "asset_count": assets.len(),
        "assets": assets,
    });
    let raw = serde_json::to_string_pretty(&payload)?;
    let mut response = Response::new(Body::from(raw));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"polyforge-library-export.json\""),
    );
    Ok(response)
}

// ---------------------------------------------------------------------------
// Settings / system
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct SettingsView {
    app_name: &'static str,
    version: &'static str,
    home: String,
    library_root: String,
    data_dir: String,
    cache_dir: String,
    db_path: String,
    config_path: String,
    max_concurrent_downloads: usize,
    catalog_cache_hours: u64,
    platform: &'static str,
    arch: &'static str,
    active_jobs: usize,
    catalog_cache_files: usize,
    catalog_cache_bytes: u64,
}

fn build_settings_view(state: &AppState) -> ApiResult<SettingsView> {
    let cfg = state.config.read().unwrap().clone();
    let (cache_files, cache_bytes) = state.catalogs.cache_files_info();
    Ok(SettingsView {
        app_name: "PolyForge",
        version: env!("CARGO_PKG_VERSION"),
        home: state.paths.home.display().to_string(),
        library_root: state.paths.library_root.display().to_string(),
        data_dir: state.paths.data_dir.display().to_string(),
        cache_dir: state.paths.cache_dir.display().to_string(),
        db_path: state.paths.db_path.display().to_string(),
        config_path: state.paths.config_path.display().to_string(),
        max_concurrent_downloads: cfg.max_concurrent_downloads,
        catalog_cache_hours: cfg.catalog_cache_hours,
        platform: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        active_jobs: state.db.count_active_jobs()?,
        catalog_cache_files: cache_files,
        catalog_cache_bytes: cache_bytes,
    })
}

async fn get_settings(State(state): State<AppState>) -> ApiResult<Json<SettingsView>> {
    Ok(Json(build_settings_view(&state)?))
}

#[derive(Deserialize)]
struct PatchSettingsRequest {
    max_concurrent_downloads: Option<usize>,
    catalog_cache_hours: Option<u64>,
}

async fn patch_settings(
    State(state): State<AppState>,
    Json(req): Json<PatchSettingsRequest>,
) -> ApiResult<Json<SettingsView>> {
    let mut updated = state.config.read().unwrap().clone();
    if let Some(value) = req.max_concurrent_downloads {
        if !(1..=6).contains(&value) {
            return Err(AppError::bad_request("并发下载数需在 1 到 6 之间"));
        }
        updated.max_concurrent_downloads = value;
    }
    if let Some(hours) = req.catalog_cache_hours {
        if !(1..=168).contains(&hours) {
            return Err(AppError::bad_request("目录缓存时长需在 1 到 168 小时之间"));
        }
        updated.catalog_cache_hours = hours;
    }
    updated = updated.normalized();
    save_config(&state.paths.config_path, &updated)?;
    state.jobs.set_max_concurrency(updated.max_concurrent_downloads);
    *state.config.write().unwrap() = updated;
    Ok(Json(build_settings_view(&state)?))
}

#[derive(Deserialize)]
struct OpenDirRequest {
    target: String,
}

async fn open_system_dir(
    State(state): State<AppState>,
    Json(req): Json<OpenDirRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    let path: PathBuf = match req.target.as_str() {
        "library" | "assets" => state.paths.library_root.clone(),
        "data" => state.paths.data_dir.clone(),
        "cache" => state.paths.cache_dir.clone(),
        "home" => state.paths.home.clone(),
        other => return Err(AppError::bad_request(format!("未知目录类型：{other}"))),
    };
    tokio::fs::create_dir_all(&path).await?;
    open_path_in_file_manager(&path)?;
    Ok(Json(json!({ "ok": true, "path": path.display().to_string() })))
}

// ---------------------------------------------------------------------------
// Embedded web UI
// ---------------------------------------------------------------------------

#[derive(RustEmbed)]
#[folder = "web/"]
struct WebAssets;

async fn static_handler(method: Method, uri: Uri) -> Response {
    let path = uri.path();
    if path.starts_with("/api/") || path == "/api" {
        return AppError::not_found("接口不存在").into_response();
    }
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }

    let requested = path.trim_start_matches('/');
    let requested = if requested.is_empty() {
        "index.html"
    } else {
        requested
    };

    let mut render_path = requested;
    let mut file = WebAssets::get(render_path);
    if file.is_none() && !requested.contains('.') {
        render_path = "index.html";
        file = WebAssets::get(render_path);
    }

    let Some(file) = file else {
        return (StatusCode::NOT_FOUND, "Not Found").into_response();
    };

    let mime = mime_guess::from_path(render_path).first_or_octet_stream();
    let mut content_type = mime.essence_str().to_string();
    if content_type.starts_with("text/")
        || matches!(
            content_type.as_str(),
            "application/javascript" | "application/json" | "image/svg+xml"
        )
    {
        content_type.push_str("; charset=utf-8");
    }
    let cache = if render_path == "index.html" {
        "no-cache"
    } else if render_path.starts_with("vendor/") {
        "public, max-age=86400"
    } else {
        "no-cache"
    };

    let mut response = Response::new(if method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(file.data.into_owned())
    });
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&content_type)
            .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_str(cache).unwrap_or_else(|_| HeaderValue::from_static("no-cache")),
    );
    response
}