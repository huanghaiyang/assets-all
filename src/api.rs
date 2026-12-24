use crate::catalog::{CatalogQueryParams, CatalogService};
use crate::config::{
    poly_pizza_api_key, save_config, sketchfab_api_token, unix_now, AppConfig, Paths,
};
use crate::db::Db;
use crate::downloads::JobManager;
use crate::error::{ApiResult, AppError};
use crate::external_calls::{
    attach_meta, extract_caller, query_for_log, rest_action, sanitize_log_text, transport_for_path,
    ExternalCallLog, ExternalCallMeta, ExternalCallStats, CALLER_HEADER_DISPLAY,
    MAX_STORED_CALLS, UNDECLARED_CALLER,
};
use crate::import::{
    finalize_staged_import, make_unique_name, sanitize_upload_name, MAX_IMPORT_FILES,
    MAX_IMPORT_FILE_BYTES, MAX_IMPORT_TOTAL_BYTES,
};
use crate::library::{
    asset_dir, content_type_for, detail_from_record, open_path_in_file_manager,
    summary_from_record,
};
use crate::mcp;
use crate::migration::{
    export_migration_package, import_migration_package, relocate_library, ConflictPolicy,
    ImportOutcome, ImportResult,
};
use crate::models::*;
use crate::search::{
    fetch_asset_files, get_asset_detail, get_local_asset_detail, search, SearchParams,
};
use crate::providers::ambientcg::AmbientCgProvider;
use crate::providers::cgbookcase::CgBookcaseProvider;
use crate::providers::kenney::KenneyProvider;
use crate::providers::polyhaven::PolyHavenProvider;
use crate::providers::polypizza::PolyPizzaProvider;
use crate::providers::sharetextures::ShareTexturesProvider;
use crate::providers::sketchfab::SketchfabProvider;
use crate::providers::smithsonian::SmithsonianProvider;
use crate::providers::texturecan::TextureCanProvider;
use crate::providers::{sanitize_relative_path, ProviderRegistry};
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{header, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream::{self, Stream};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

/// Upper bound for an uploaded migration package (32 GiB).
const MAX_IMPORT_BYTES: usize = 32 * 1024 * 1024 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub paths: Paths,
    pub config: Arc<RwLock<AppConfig>>,
    pub db: Arc<Db>,
    pub providers: Arc<ProviderRegistry>,
    pub catalogs: Arc<CatalogService>,
    pub jobs: Arc<JobManager>,
    pub http: reqwest::Client,
    /// Serializes library relocation, migration package import/export and new
    /// download jobs so a migration never races with active downloads.
    pub migration_lock: Arc<tokio::sync::Mutex<()>>,
    /// Monotonic revision of the external call log; bumped after every persisted
    /// call (or clear) so the workbench can refresh only while it is being viewed.
    external_calls_revision: tokio::sync::watch::Sender<u64>,
}

impl AppState {
    pub fn external_calls_revision(&self) -> u64 {
        *self.external_calls_revision.borrow()
    }

    pub fn bump_external_calls_revision(&self) -> u64 {
        let mut next = 0;
        self.external_calls_revision.send_modify(|revision| {
            *revision = revision.wrapping_add(1);
            next = *revision;
        });
        next
    }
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

    let max_concurrency = config.max_concurrent_downloads.clamp(1, 6);
    let config = Arc::new(RwLock::new(config.normalized()));

    let mut registry = ProviderRegistry::new();
    registry.register(Arc::new(PolyHavenProvider::new(api_client.clone())));
    registry.register(Arc::new(AmbientCgProvider::new(api_client.clone())));
    registry.register(Arc::new(PolyPizzaProvider::new(
        api_client.clone(),
        Arc::clone(&config),
    )));
    registry.register(Arc::new(SketchfabProvider::new(
        api_client.clone(),
        Arc::clone(&config),
    )));
    registry.register(Arc::new(CgBookcaseProvider::new(api_client.clone())));
    registry.register(Arc::new(TextureCanProvider::new(api_client.clone())));
    registry.register(Arc::new(ShareTexturesProvider::new(api_client.clone())));
    registry.register(Arc::new(KenneyProvider::new(api_client.clone())));
    registry.register(Arc::new(SmithsonianProvider::new(api_client.clone())));
    let providers = Arc::new(registry);

    let catalogs = Arc::new(CatalogService::new(
        Arc::clone(&providers),
        paths.cache_dir.clone(),
        Arc::clone(&config),
    ));
    let jobs = Arc::new(JobManager::new(
        Arc::clone(&db),
        paths.clone(),
        Arc::clone(&config),
        api_client.clone(),
        download_client,
        max_concurrency,
    ));

    let (external_calls_revision, _) = tokio::sync::watch::channel(0u64);
    Ok(AppState {
        paths,
        config,
        db,
        providers,
        catalogs,
        jobs,
        http: api_client,
        migration_lock: Arc::new(tokio::sync::Mutex::new(())),
        external_calls_revision,
    })
}

/// Read-only retrieval surface opened to external programs (Doubao, LLMs,
/// agents, scripts). Only these routes receive permissive CORS headers; asset
/// management endpoints stay same-origin for the embedded workbench.
pub fn router(state: AppState) -> Router {
    let external = Router::new()
        .route("/api/search", get(search_assets_get).post(search_assets_post))
        .route("/api/providers", get(list_providers))
        .route("/api/assets/{provider}/{id}", get(get_asset_detail_handler))
        .route("/api/assets/{provider}/{id}/files", get(get_asset_files))
        .route("/api/local-assets/{id}", get(get_local_asset_handler))
        .route("/api/external/manifest", get(get_external_manifest))
        .route(
            "/mcp",
            get(mcp::mcp_get).post(mcp::mcp_post).delete(mcp::mcp_delete),
        )
        .layer(middleware::from_fn_with_state(state.clone(), external_guard))
        .layer(middleware::from_fn(external_cors));

    Router::new()
        .merge(external)
        .route("/api/health", get(health))
        .route("/api/overview", get(overview))
        .route("/api/catalog", get(get_catalog))
        .route("/api/cache/refresh", post(refresh_cache))
        .route("/api/providers/{provider}/assets/{id}/files", get(get_asset_files))
        .route("/api/providers/{provider}/image", get(provider_image))
        .route("/api/downloads", get(list_downloads).post(create_download))
        .route("/api/downloads/clear-finished", post(clear_finished_downloads))
        .route("/api/downloads/{id}", get(get_download).delete(delete_download))
        .route("/api/downloads/{id}/cancel", post(cancel_download))
        .route("/api/downloads/{id}/retry", post(retry_download))
        .route("/api/library", get(list_library))
        .route("/api/library/import-texture", post(import_texture))
        .route("/api/library/export", get(export_library))
        .route("/api/library/verify", post(verify_library))
        .route("/api/library/{id}", get(get_library_asset).delete(delete_library_asset))
        .route("/api/library/{id}/cover", get(library_cover))
        .route("/api/library/{id}/open", post(open_library_folder))
        .route("/api/library/{id}/raw/{*path}", get(library_raw))
        .route("/api/settings", get(get_settings).patch(patch_settings))
        .route("/api/migration/relocate", post(migrate_relocate))
        .route("/api/migration/export", get(migrate_export))
        .route("/api/migration/import", post(migrate_import))
        .route("/api/system/open", post(open_system_dir))
        .route(
            "/api/external/calls",
            get(list_external_calls_handler).delete(clear_external_calls_handler),
        )
        .route("/api/external/calls/stream", get(external_calls_stream))
        .layer(DefaultBodyLimit::max(MAX_IMPORT_BYTES))
        .fallback(static_handler)
        .with_state(state)
}

async fn external_cors(
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let is_preflight = request.method() == Method::OPTIONS;
    let mut response = if is_preflight {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(request).await
    };
    let headers = response.headers_mut();
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, DELETE, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static(
            "Content-Type, Accept, Authorization, Mcp-Protocol-Version, Mcp-Session-Id, X-PolyForge-Caller",
        ),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("Mcp-Session-Id"),
    );
    headers.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("86400"));
    response
}

fn caller_rejected_response(path: &str, message: &str) -> Response {
    if path == "/mcp" {
        let mut response = (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32600, "message": message }
            })),
        )
            .into_response();
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    } else {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": message,
                "code": "caller_identity_required",
                "header": CALLER_HEADER_DISPLAY
            })),
        )
            .into_response()
    }
}

/// Persists one call row and notifies live viewers of the workbench call log.
/// A logging failure must never block the external response.
fn record_external_call(state: &AppState, log: &ExternalCallLog) {
    match state.db.insert_external_call(log) {
        Ok(_) => {
            state.bump_external_calls_revision();
        }
        Err(err) => tracing::warn!("写入外部调用记录失败：{err:#}"),
    }
}

/// Guard for every externally reachable route: the caller must declare who it
/// is via `X-PolyForge-Caller`, and every attempt (including rejected ones and
/// MCP JSON-RPC calls) is written to the SQLite `external_calls` table.
async fn external_guard(
    State(state): State<AppState>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let method = request.method().clone();
    let uri = request.uri().clone();
    let path = uri.path().to_string();
    let query = query_for_log(uri.query().unwrap_or(""));
    let transport = transport_for_path(&path);
    let default_action = rest_action(&path);
    let user_agent = request
        .headers()
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| sanitize_log_text(value, 160));
    let started = Instant::now();

    let caller = match extract_caller(request.headers()) {
        Ok(caller) => caller,
        Err(err) => {
            let message = err.message();
            let response = caller_rejected_response(&path, &message);
            let duration_ms = started.elapsed().as_millis().min(i64::MAX as u128) as i64;
            let mut log = ExternalCallLog::new(
                UNDECLARED_CALLER,
                transport,
                method.as_str(),
                &path,
                default_action,
            );
            log.ts = unix_now();
            log.query = query;
            log.status = response.status().as_u16() as i64;
            log.ok = false;
            log.duration_ms = duration_ms;
            log.user_agent = user_agent;
            log.error = Some(message);
            record_external_call(&state, &log);
            return response;
        }
    };

    let response = next.run(request).await;
    let status = response.status();
    let meta = response
        .extensions()
        .get::<ExternalCallMeta>()
        .cloned()
        .unwrap_or_default();
    let ok = status.is_success() && meta.error.is_none();
    let error = meta.error.clone().or_else(|| {
        if status.is_success() {
            None
        } else {
            Some(format!("HTTP {}", status.as_u16()))
        }
    });
    let action = meta
        .action
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(default_action)
        .to_string();

    let mut log = ExternalCallLog::new(&caller, transport, method.as_str(), &path, action);
    log.ts = unix_now();
    log.query = query;
    log.status = status.as_u16() as i64;
    log.ok = ok;
    log.duration_ms = started.elapsed().as_millis().min(i64::MAX as u128) as i64;
    log.result_count = meta.result_count.map(|count| count.min(i64::MAX as usize) as i64);
    log.user_agent = user_agent;
    log.error = error;
    record_external_call(&state, &log);
    response
}

fn request_base_url(headers: &axum::http::HeaderMap) -> String {
    let host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get(header::HOST))
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("127.0.0.1:8787");
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| *value == "http" || *value == "https")
        .unwrap_or("http");
    format!("{proto}://{host}")
}

async fn get_external_manifest(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> Json<serde_json::Value> {
    let base = request_base_url(&headers);
    let providers: Vec<serde_json::Value> = state
        .providers
        .list()
        .into_iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "kinds": p.kinds,
                "license": p.license,
                "requires_auth": p.requires_auth,
                "auth_configured": p.auth_configured
            })
        })
        .collect();
    Json(json!({
        "name": "PolyForge",
        "version": env!("CARGO_PKG_VERSION"),
        "description": "本地优先的多来源 PBR 贴图与 3D 模型资产库，提供只读检索入口。",
        "base_url": base,
        "read_only": true,
        "caller_identity": {
            "required": true,
            "header": CALLER_HEADER_DISPLAY,
            "example": "X-PolyForge-Caller: doubao",
            "description": "所有外部 REST 与 MCP 请求都必须携带该请求头，明确声明调用方是谁（ASCII 名称，1–64 个字符，可包含字母、数字、空格与 _ - . / : @ + ( ) [ ]）。缺失、空白或非法时返回 HTTP 400（MCP 返回 JSON-RPC 错误），并记为“（未声明调用方）”；浏览器 CORS 预检 OPTIONS 除外。",
            "logged": true
        },
        "call_log": {
            "enabled": true,
            "storage": "SQLite external_calls",
            "retention": MAX_STORED_CALLS,
            "view_endpoint": "/api/external/calls",
            "view_methods": ["GET", "DELETE"],
            "live_stream": "/api/external/calls/stream",
            "revision_field": "revision",
            "internal_only": true,
            "notes": "仅内嵌工作台同源访问（不开放 CORS），用于查看与清空调用记录；记录调用方、通道、方法、路径、操作、查询、状态码、成功/失败、耗时、结果数、客户端与错误。新调用落库后通过 SSE 推送 revision，调用记录卡片正在被查看时自动刷新。"
        },
        "external_api": {
            "auth": format!("所有端点必须携带请求头 {CALLER_HEADER_DISPLAY}"),
            "search": {
                "method": "GET / POST",
                "path": "/api/search",
                "params": ["q", "scope", "provider", "kind", "category", "limit", "page", "refresh"],
                "notes": "scope=all|catalog|library；kind=all|texture|model；provider 支持逗号分隔多个来源；GET 使用查询参数，POST 接受同名字段 JSON（q 可写作 query）。"
            },
            "asset_detail": { "method": "GET", "path": "/api/assets/{provider}/{asset_id}" },
            "asset_files": { "method": "GET", "path": "/api/assets/{provider}/{asset_id}/files?kind=texture|model" },
            "local_asset_detail": { "method": "GET", "path": "/api/local-assets/{id}" },
            "providers": { "method": "GET", "path": "/api/providers" },
            "manifest": { "method": "GET", "path": "/api/external/manifest" }
        },
        "mcp": {
            "url": format!("{base}/mcp"),
            "transport": "streamable-http",
            "required_headers": { CALLER_HEADER_DISPLAY: "doubao" },
            "protocol_versions": mcp::SUPPORTED_PROTOCOL_VERSIONS,
            "tools": mcp::tool_names(),
            "config_example": {
                "mcpServers": {
                    "polyforge": {
                        "type": "http",
                        "url": format!("{base}/mcp"),
                        "headers": { CALLER_HEADER_DISPLAY: "doubao" }
                    }
                }
            }
        },
        "providers": providers,
        "notes": [
            format!("所有外部 REST 接口与 MCP 端点都必须携带 {CALLER_HEADER_DISPLAY} 请求头声明调用方身份，例如 doubao、claude-code、my-script；缺失或非法返回 HTTP 400。"),
            "每次外部调用（含未声明调用方的被拒请求与 MCP JSON-RPC 调用）都会写入本机 SQLite 调用记录，可在工作台「外部接入」页查看、筛选与清空；正在查看调用记录时会随新调用自动刷新。",
            "以上外部检索接口与 MCP 工具全部只读，不会创建下载任务、修改配置或删除资产。",
            "服务默认仅监听 127.0.0.1；如需局域网或公网访问，请通过反向代理并限制访问来源。",
            "默认检索本地目录缓存，速度快且不访问来源站点；refresh=true 或 POST /api/cache/refresh 可刷新目录。",
            "中文检索建议转成英文关键词，例如 砖墙 -> brick wall、木地板 -> wood floor。",
            "结果中的相对 detail_url / files_url 需拼上 base_url 后访问。"
        ]
    }))
}

async fn search_assets_get(
    State(state): State<AppState>,
    Query(params): Query<SearchParams>,
) -> ApiResult<Response> {
    let response = search(&state, &params).await?;
    let total = response.total;
    let rendered = attach_meta(
        Json(response).into_response(),
        ExternalCallMeta::new("检索").with_result_count(total),
    );
    Ok(rendered)
}

async fn search_assets_post(
    State(state): State<AppState>,
    Json(params): Json<SearchParams>,
) -> ApiResult<Response> {
    let response = search(&state, &params).await?;
    let total = response.total;
    let rendered = attach_meta(
        Json(response).into_response(),
        ExternalCallMeta::new("检索").with_result_count(total),
    );
    Ok(rendered)
}

async fn get_asset_detail_handler(
    State(state): State<AppState>,
    Path((provider_id, asset_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let detail = get_asset_detail(&state, &provider_id, &asset_id).await?;
    Ok(attach_meta(
        Json(detail).into_response(),
        ExternalCallMeta::new("素材详情").with_result_count(1),
    ))
}

async fn get_local_asset_handler(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let detail = get_local_asset_detail(&state, &id)?;
    Ok(attach_meta(
        Json(detail).into_response(),
        ExternalCallMeta::new("本地资产详情").with_result_count(1),
    ))
}

// ---------------------------------------------------------------------------
// External call log (workbench same-origin management API, not CORS-exposed)
// ---------------------------------------------------------------------------

#[derive(Deserialize, Default)]
struct ExternalCallsQuery {
    caller: Option<String>,
    transport: Option<String>,
    limit: Option<usize>,
}

#[derive(Serialize)]
struct ExternalCallsResponse {
    calls: Vec<ExternalCallLog>,
    stats: ExternalCallStats,
    limit: usize,
    retention: usize,
    /// Latest in-memory revision captured before the queries; the SSE stream
    /// sends a new revision whenever another call is persisted or logs cleared.
    revision: u64,
}

async fn list_external_calls_handler(
    State(state): State<AppState>,
    Query(query): Query<ExternalCallsQuery>,
) -> ApiResult<Json<ExternalCallsResponse>> {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let caller = query
        .caller
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let transport = query
        .transport
        .as_deref()
        .map(str::trim)
        .filter(|value| *value == "rest" || *value == "mcp");
    // Read the revision before querying so a call that lands while we query is
    // guaranteed to produce a newer SSE revision and trigger one more refresh.
    let revision = state.external_calls_revision();
    let calls = state.db.list_external_calls(limit, caller, transport)?;
    let stats = state.db.external_call_stats()?;
    Ok(Json(ExternalCallsResponse {
        calls,
        stats,
        limit,
        retention: MAX_STORED_CALLS,
        revision,
    }))
}

fn external_calls_event(revision: u64) -> Event {
    Event::default().data(format!(r#"{{"revision":{revision}}}"#))
}

/// Same-origin SSE stream used by the workbench call-log card: sends the
/// current revision on connect, then one revision event per persisted call
/// (or clear). No CORS headers; this is an internal management endpoint.
async fn external_calls_stream(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.external_calls_revision.subscribe();
    let stream = stream::unfold((rx, true), |(mut rx, first)| async move {
        if first {
            let revision = *rx.borrow_and_update();
            return Some((
                Ok::<Event, Infallible>(external_calls_event(revision)),
                (rx, false),
            ));
        }
        if rx.changed().await.is_err() {
            return None;
        }
        let revision = *rx.borrow_and_update();
        Some((Ok(external_calls_event(revision)), (rx, false)))
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn clear_external_calls_handler(
    State(state): State<AppState>,
) -> ApiResult<Json<serde_json::Value>> {
    let deleted = state.db.clear_external_calls()?;
    if deleted > 0 {
        state.bump_external_calls_revision();
    }
    Ok(Json(json!({ "ok": true, "deleted": deleted })))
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

#[derive(Deserialize, Default)]
struct OverviewQuery {
    provider: Option<String>,
}

async fn build_overview(state: &AppState, provider_id: &str) -> ApiResult<OverviewResponse> {
    let catalog = state.catalogs.overview(provider_id).await?;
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

async fn overview(
    State(state): State<AppState>,
    Query(query): Query<OverviewQuery>,
) -> ApiResult<Json<OverviewResponse>> {
    let provider_id = query
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("polyhaven");
    Ok(Json(build_overview(&state, provider_id).await?))
}

#[allow(dead_code)]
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

async fn list_providers(State(state): State<AppState>) -> Response {
    let active = state.providers.list();
    let count = active.len();
    attach_meta(
        Json(ProvidersResponse {
            active,
            roadmap: Vec::new(),
        })
        .into_response(),
        ExternalCallMeta::new("来源列表").with_result_count(count),
    )
}

async fn get_catalog(
    State(state): State<AppState>,
    Query(params): Query<CatalogQueryParams>,
) -> ApiResult<Json<CatalogResponse>> {
    Ok(Json(state.catalogs.query(&params).await?))
}

#[derive(Deserialize, Default)]
struct RefreshQuery {
    provider: Option<String>,
}

async fn refresh_cache(
    State(state): State<AppState>,
    Query(query): Query<RefreshQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let requested = query
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let single = requested.is_some();
    let ids: Vec<String> = match &requested {
        Some(id) => vec![id.clone()],
        None => state.providers.list().into_iter().map(|p| p.id).collect(),
    };
    let mut results = Vec::new();
    let mut ok_any = false;
    let mut first_error: Option<String> = None;
    for id in ids {
        if state.providers.get(&id).is_none() {
            let message = format!("未知来源：{id}");
            if first_error.is_none() {
                first_error = Some(message.clone());
            }
            results.push(json!({ "provider": id, "ok": false, "error": message }));
            continue;
        }
        match state.catalogs.refresh(&id).await {
            Ok(overview) => {
                ok_any = true;
                results.push(json!({ "provider": id, "ok": true, "catalog": overview }));
            }
            Err(e) => {
                let message = format!("{e:#}");
                if first_error.is_none() {
                    first_error = Some(message.clone());
                }
                results.push(json!({ "provider": id, "ok": false, "error": message }));
            }
        }
    }
    if single && !ok_any {
        return Err(AppError::bad_request(
            first_error.unwrap_or_else(|| "刷新目录缓存失败".to_string()),
        ));
    }
    Ok(Json(json!({ "ok": ok_any, "results": results })))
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
    let catalog = fetch_asset_files(&state, &provider_id, &asset_id, query.kind.as_deref()).await?;
    Ok(Json(catalog))
}

#[derive(Deserialize)]
struct ImageProxyQuery {
    url: String,
}

/// Proxies thumbnail images for sources whose CDN requires an API key header
/// (Poly Pizza's static.poly.pizza). Only allowlisted HTTPS hosts are fetched.
async fn provider_image(
    State(state): State<AppState>,
    Path(provider_id): Path<String>,
    Query(query): Query<ImageProxyQuery>,
) -> ApiResult<Response> {
    if provider_id != "polypizza" {
        return Err(AppError::not_found("该来源不需要图片代理"));
    }
    let parsed = reqwest::Url::parse(query.url.trim())
        .map_err(|_| AppError::bad_request("图片地址无效"))?;
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if parsed.scheme() != "https" || !(host == "poly.pizza" || host.ends_with(".poly.pizza")) {
        return Err(AppError::bad_request("图片地址不在允许的来源域名内"));
    }
    let key = {
        let cfg = state.config.read().unwrap();
        poly_pizza_api_key(&cfg)
    }
    .ok_or_else(|| AppError::bad_request("尚未配置 Poly Pizza API Key"))?;
    let resp = state
        .http
        .get(parsed)
        .header("x-auth-token", key)
        .timeout(Duration::from_secs(25))
        .send()
        .await
        .map_err(|e| AppError::internal(format!("拉取来源缩略图失败：{e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::bad_request(format!(
            "来源缩略图返回 HTTP {}",
            resp.status().as_u16()
        )));
    }
    let content_type = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("image/webp")
        .to_string();
    if !content_type.to_ascii_lowercase().starts_with("image/") {
        return Err(AppError::bad_request("来源返回的不是图片"));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| AppError::internal(format!("读取来源缩略图失败：{e}")))?;
    if bytes.is_empty() || bytes.len() > 12 * 1024 * 1024 {
        return Err(AppError::bad_request("来源缩略图大小异常"));
    }
    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&content_type)
            .unwrap_or_else(|_| HeaderValue::from_static("image/webp")),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=3600"),
    );
    Ok(response)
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
    let _migration_guard = state.migration_lock.lock().await;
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
            archive: f.archive,
            auth: f.auth,
            referer: f.referer,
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

/// Import user-supplied PBR texture maps via multipart upload. Used by the web
/// workbench's "添加贴图" dialog and, since the desktop app embeds the same web
/// workbench, by the CPUI desktop app as well.
async fn import_texture(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> ApiResult<Json<LocalAssetDetail>> {
    let staging = state
        .paths
        .staging_dir()
        .join(format!("upload-{}", uuid::Uuid::new_v4().simple()));
    tokio::fs::create_dir_all(&staging).await?;
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut used: HashSet<String> = HashSet::new();
    let mut title: Option<String> = None;
    let mut total_bytes: u64 = 0;

    let stream_result: ApiResult<()> = async {
        loop {
            let mut field = match multipart.next_field().await {
                Ok(Some(field)) => field,
                Ok(None) => break,
                Err(e) => return Err(AppError::bad_request(format!("上传数据解析失败：{e}"))),
            };
            let field_name = field.name().unwrap_or("").to_string();
            let file_name = field.file_name().map(str::to_string);
            if file_name.is_none() && field_name == "title" {
                let text = field
                    .text()
                    .await
                    .map_err(|e| AppError::bad_request(format!("读取标题失败：{e}")))?;
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    title = Some(trimmed.chars().take(120).collect());
                }
                continue;
            }
            let Some(original) = file_name else {
                continue;
            };
            let stored = sanitize_upload_name(&original).ok_or_else(|| {
                AppError::bad_request(format!(
                    "不支持的贴图格式：{original}（支持 png / jpg / webp / tga / bmp / tif / exr / hdr）"
                ))
            })?;
            if entries.len() >= MAX_IMPORT_FILES {
                return Err(AppError::bad_request(format!(
                    "一次最多添加 {MAX_IMPORT_FILES} 个贴图文件"
                )));
            }
            let stored = make_unique_name(&mut used, stored);
            let path = staging.join(&stored);
            let mut file = tokio::fs::File::create(&path)
                .await
                .map_err(|e| AppError::internal(format!("保存上传文件失败：{e}")))?;
            let mut file_bytes = 0u64;
            loop {
                match field.chunk().await {
                    Ok(Some(chunk)) => {
                        file_bytes += chunk.len() as u64;
                        total_bytes += chunk.len() as u64;
                        if file_bytes > MAX_IMPORT_FILE_BYTES {
                            return Err(AppError::bad_request(format!(
                                "单个贴图文件不能超过 {} MB",
                                MAX_IMPORT_FILE_BYTES / 1024 / 1024
                            )));
                        }
                        if total_bytes > MAX_IMPORT_TOTAL_BYTES {
                            return Err(AppError::bad_request(
                                "一次导入的贴图总大小不能超过 4 GB",
                            ));
                        }
                        file.write_all(&chunk).await.map_err(|e| {
                            AppError::internal(format!("写入上传文件失败：{e}"))
                        })?;
                    }
                    Ok(None) => break,
                    Err(e) => {
                        return Err(AppError::bad_request(format!("读取上传文件失败：{e}")))
                    }
                }
            }
            file.flush()
                .await
                .map_err(|e| AppError::internal(format!("写入上传文件失败：{e}")))?;
            if file_bytes == 0 {
                return Err(AppError::bad_request(format!("贴图文件为空：{original}")));
            }
            entries.push((stored, original));
        }
        if entries.is_empty() {
            return Err(AppError::bad_request("请至少选择一个贴图文件"));
        }
        Ok(())
    }
    .await;

    if let Err(e) = stream_result {
        let _ = tokio::fs::remove_dir_all(&staging).await;
        return Err(e);
    }
    let result = finalize_staged_import(&state, staging.clone(), entries, title).await;
    if result.is_err() {
        let _ = tokio::fs::remove_dir_all(&staging).await;
    }
    Ok(Json(result?))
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
    Ok(Json(get_local_asset_detail(&state, &id)?))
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
    let dir = state.paths.library_root().join(safe_dest);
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
        "library_root": state.paths.library_root().display().to_string(),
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
// Data migration
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct RelocateRequest {
    target_dir: String,
}

#[derive(Serialize)]
struct RelocateResponse {
    ok: bool,
    result: crate::migration::RelocateResult,
    settings: SettingsView,
}

async fn migrate_relocate(
    State(state): State<AppState>,
    Json(req): Json<RelocateRequest>,
) -> ApiResult<Json<RelocateResponse>> {
    let _guard = state.migration_lock.lock().await;
    let active = state.db.count_active_jobs()?;
    if active > 0 {
        return Err(AppError::conflict(format!(
            "有 {active} 个正在进行的下载任务，请等待完成或取消后再迁移资产库"
        )));
    }
    let target = req.target_dir.trim().to_string();
    if target.is_empty() {
        return Err(AppError::bad_request("请填写目标目录"));
    }
    let paths = state.paths.clone();
    let db = Arc::clone(&state.db);
    let cfg = state.config.read().unwrap().clone();
    let outcome = tokio::task::spawn_blocking(move || relocate_library(&paths, &db, &cfg, &target))
        .await
        .map_err(|err| AppError::internal(format!("迁移任务异常：{err}")))?
        .map_err(|err| AppError::bad_request(format!("{err:#}")))?;
    *state.config.write().unwrap() = outcome.config.clone();
    Ok(Json(RelocateResponse {
        ok: true,
        result: outcome.result,
        settings: build_settings_view(&state)?,
    }))
}

#[derive(Deserialize, Default)]
struct ExportPackageParams {
    include_credentials: Option<String>,
}

fn query_flag(value: Option<&str>) -> bool {
    matches!(
        value.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("1") | Some("true") | Some("yes") | Some("on")
    )
}

async fn migrate_export(
    State(state): State<AppState>,
    Query(params): Query<ExportPackageParams>,
) -> ApiResult<Response> {
    let include_credentials = query_flag(params.include_credentials.as_deref());
    let _guard = state.migration_lock.lock().await;
    let active = state.db.count_active_jobs()?;
    if active > 0 {
        return Err(AppError::conflict(format!(
            "有 {active} 个正在进行的下载任务，请等待完成或取消后再导出迁移包"
        )));
    }
    let paths = state.paths.clone();
    let db = Arc::clone(&state.db);
    let cfg = state.config.read().unwrap().clone();
    let outcome = tokio::task::spawn_blocking(move || {
        export_migration_package(&paths, &db, &cfg, include_credentials)
    })
    .await
    .map_err(|err| AppError::internal(format!("导出任务异常：{err}")))?
    .map_err(|err| AppError::bad_request(format!("导出迁移包失败：{err:#}")))?;

    let file = tokio::fs::File::open(&outcome.path)
        .await
        .map_err(|err| AppError::internal(format!("读取迁移包失败：{err}")))?;
    let stream = ReaderStream::new(file);
    let mut response = Response::new(Body::from_stream(stream));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&outcome.bytes.to_string())
            .map_err(|err| AppError::internal(format!("生成响应头失败：{err}")))?,
    );
    let disposition = format!(
        "attachment; filename=\"polyforge-migration.zip\"; filename*=UTF-8''{}",
        urlencoding::encode(&outcome.filename)
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&disposition)
            .map_err(|err| AppError::internal(format!("生成响应头失败：{err}")))?,
    );
    let extra_headers: [(&'static str, String); 6] = [
        ("x-polyforge-export-filename", outcome.filename.clone()),
        ("x-polyforge-asset-count", outcome.manifest.asset_count.to_string()),
        ("x-polyforge-file-count", outcome.manifest.file_count.to_string()),
        ("x-polyforge-total-bytes", outcome.manifest.total_bytes.to_string()),
        ("x-polyforge-package-bytes", outcome.bytes.to_string()),
        (
            "x-polyforge-includes-credentials",
            if outcome.manifest.includes_credentials { "1" } else { "0" }.to_string(),
        ),
    ];
    for (name, value) in extra_headers {
        let header_value = HeaderValue::from_str(&value)
            .map_err(|err| AppError::internal(format!("生成响应头失败：{err}")))?;
        headers.insert(name, header_value);
    }
    Ok(response)
}

async fn migrate_import(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> ApiResult<Json<serde_json::Value>> {
    let _guard = state.migration_lock.lock().await;
    let active = state.db.count_active_jobs()?;
    if active > 0 {
        return Err(AppError::conflict(format!(
            "有 {active} 个正在进行的下载任务，请等待完成或取消后再导入迁移包"
        )));
    }

    let tmp_dir = state.paths.migration_tmp_dir();
    tokio::fs::create_dir_all(&tmp_dir).await?;
    let upload_path = tmp_dir.join(format!("upload-{}.zip", uuid::Uuid::new_v4().simple()));

    let outcome: ApiResult<ImportOutcome> = (async {
        let mut conflict = ConflictPolicy::Skip;
        let mut apply_credentials = false;
        let mut file_seen = false;

        while let Some(mut field) = multipart
            .next_field()
            .await
            .map_err(|err| AppError::bad_request(format!("读取上传内容失败：{err}")))?
        {
            let name = field.name().unwrap_or("").to_string();
            match name.as_str() {
                "conflict" => {
                    let text = field
                        .text()
                        .await
                        .map_err(|err| AppError::bad_request(format!("读取冲突策略失败：{err}")))?;
                    conflict = ConflictPolicy::parse(&text);
                }
                "apply_credentials" => {
                    let text = field
                        .text()
                        .await
                        .map_err(|err| AppError::bad_request(format!("读取凭证选项失败：{err}")))?;
                    apply_credentials = query_flag(Some(&text));
                }
                "file" => {
                    let file_name = field.file_name().unwrap_or("migration.zip").to_string();
                    tracing::info!("接收迁移包上传：{file_name}");
                    let mut out = tokio::fs::File::create(&upload_path)
                        .await
                        .map_err(|err| AppError::internal(format!("创建上传临时文件失败：{err}")))?;
                    let mut total = 0usize;
                    while let Some(chunk) = field
                        .chunk()
                        .await
                        .map_err(|err| AppError::bad_request(format!("上传迁移包中断：{err}")))?
                    {
                        total = total.saturating_add(chunk.len());
                        if total > MAX_IMPORT_BYTES {
                            return Err(AppError::bad_request("迁移包体积超过 32 GiB 上限"));
                        }
                        out.write_all(&chunk)
                            .await
                            .map_err(|err| AppError::internal(format!("写入上传文件失败：{err}")))?;
                    }
                    out.flush()
                        .await
                        .map_err(|err| AppError::internal(format!("写入上传文件失败：{err}")))?;
                    out.sync_all()
                        .await
                        .map_err(|err| AppError::internal(format!("写入上传文件失败：{err}")))?;
                    file_seen = true;
                }
                _ => {
                    while let Some(_chunk) = field
                        .chunk()
                        .await
                        .map_err(|err| AppError::bad_request(format!("读取上传内容失败：{err}")))?
                    {}
                }
            }
        }

        if !file_seen {
            return Err(AppError::bad_request("请选择要导入的迁移包文件"));
        }
        let active_after = state.db.count_active_jobs()?;
        if active_after > 0 {
            return Err(AppError::conflict(format!(
                "有 {active_after} 个正在进行的下载任务，请等待完成或取消后再导入迁移包"
            )));
        }

        let paths = state.paths.clone();
        let db = Arc::clone(&state.db);
        let zip_path = upload_path.clone();
        let outcome = tokio::task::spawn_blocking(move || {
            import_migration_package(&paths, &db, &zip_path, conflict, apply_credentials)
        })
        .await
        .map_err(|err| AppError::internal(format!("导入任务异常：{err}")))?
        .map_err(|err| AppError::bad_request(format!("导入迁移包失败：{err:#}")))?;

        if let Some(creds) = &outcome.credentials {
            let mut updated = state.config.read().unwrap().clone();
            let mut changed = false;
            if let Some(key) = creds.poly_pizza_api_key.as_ref() {
                updated.poly_pizza_api_key = Some(key.clone());
                changed = true;
            }
            if let Some(token) = creds.sketchfab_api_token.as_ref() {
                updated.sketchfab_api_token = Some(token.clone());
                changed = true;
            }
            if changed {
                updated = updated.normalized();
                save_config(&state.paths.config_path, &updated)?;
                *state.config.write().unwrap() = updated;
            }
        }
        Ok(outcome)
    })
    .await;

    let _ = tokio::fs::remove_file(&upload_path).await;
    let outcome = outcome?;
    let result: ImportResult = outcome.result;
    Ok(Json(json!({
        "ok": true,
        "result": result,
        "settings": build_settings_view(&state)?,
    })))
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
    exports_dir: String,
    migration_dir: String,
    db_path: String,
    config_path: String,
    library_asset_count: usize,
    library_file_count: usize,
    library_bytes: u64,
    max_concurrent_downloads: usize,
    catalog_cache_hours: u64,
    platform: &'static str,
    arch: &'static str,
    active_jobs: usize,
    catalog_cache_files: usize,
    catalog_cache_bytes: u64,
    poly_pizza_configured: bool,
    sketchfab_configured: bool,
}

fn build_settings_view(state: &AppState) -> ApiResult<SettingsView> {
    let cfg = state.config.read().unwrap().clone();
    let (cache_files, cache_bytes) = state.catalogs.cache_files_info();
    let records = state.db.list_library_records()?;
    let library_file_count: usize = records.iter().map(|r| r.file_count).sum();
    let library_bytes: u64 = records.iter().map(|r| r.size_bytes).sum();
    Ok(SettingsView {
        app_name: "PolyForge",
        version: env!("CARGO_PKG_VERSION"),
        home: state.paths.home.display().to_string(),
        library_root: state.paths.library_root().display().to_string(),
        data_dir: state.paths.data_dir.display().to_string(),
        cache_dir: state.paths.cache_dir.display().to_string(),
        exports_dir: state.paths.exports_dir().display().to_string(),
        migration_dir: state.paths.migration_tmp_dir().display().to_string(),
        db_path: state.paths.db_path.display().to_string(),
        config_path: state.paths.config_path.display().to_string(),
        library_asset_count: records.len(),
        library_file_count,
        library_bytes,
        max_concurrent_downloads: cfg.max_concurrent_downloads,
        catalog_cache_hours: cfg.catalog_cache_hours,
        platform: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        active_jobs: state.db.count_active_jobs()?,
        catalog_cache_files: cache_files,
        catalog_cache_bytes: cache_bytes,
        poly_pizza_configured: poly_pizza_api_key(&cfg).is_some(),
        sketchfab_configured: sketchfab_api_token(&cfg).is_some(),
    })
}

async fn get_settings(State(state): State<AppState>) -> ApiResult<Json<SettingsView>> {
    Ok(Json(build_settings_view(&state)?))
}

#[derive(Deserialize)]
struct PatchSettingsRequest {
    max_concurrent_downloads: Option<usize>,
    catalog_cache_hours: Option<u64>,
    poly_pizza_api_key: Option<String>,
    sketchfab_api_token: Option<String>,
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
    if let Some(value) = req.poly_pizza_api_key {
        let trimmed = value.trim();
        updated.poly_pizza_api_key = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    if let Some(value) = req.sketchfab_api_token {
        let trimmed = value.trim();
        updated.sketchfab_api_token = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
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
        "library" | "assets" => state.paths.library_root(),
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