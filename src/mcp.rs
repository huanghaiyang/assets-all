use crate::api::AppState;
use crate::external_calls::{attach_meta, ExternalCallMeta};
use crate::models::AssetKind;
use crate::search::{
    fetch_asset_files, get_asset_detail, get_local_asset_detail, search, SearchParams,
};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use std::collections::HashMap;

/// MCP protocol revisions accepted by this server. Basic tools/list and
/// tools/call work with every revision listed here.
pub const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &[
    "2025-11-25",
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
];
const DEFAULT_PROTOCOL_VERSION: &str = "2025-06-18";

const INSTRUCTIONS: &str = "PolyForge 是本地优先的多来源 PBR 贴图与 3D 模型资产库。所有外部请求必须通过 HTTP 头 X-PolyForge-Caller 明确声明调用方身份，缺失或非法会返回 HTTP 400；每次调用（含 MCP 工具调用）都会记入本机外部调用记录。检索素材优先调用 search_assets；中文需求建议先转成英文关键词（例如 砖墙 -> brick wall、木地板 -> wood floor）；需要确认可用分辨率、格式与文件大小时调用 get_asset_files；查找已下载的本地资产用 search_library / get_library_asset。所有工具均为只读，不会创建下载任务或修改本地资产库。结果中的相对 URL 基于 PolyForge 服务地址解析。";

pub fn tool_names() -> Vec<&'static str> {
    vec![
        "search_assets",
        "list_providers",
        "get_asset",
        "get_asset_files",
        "search_library",
        "get_library_asset",
    ]
}

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "search_assets",
            "description": "统一检索 PolyForge 的在线素材目录（9 个来源）与本地资产库，结果包含来源、类型、标签、是否已下载以及详情/文件清单入口。只读，不创建下载。中文关键词请先翻译成英文（如 砖墙 -> brick wall、木椅 -> wooden chair）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "检索关键词，多个词以空格分隔并需同时匹配；留空可按热门度浏览。建议使用英文。"
                    },
                    "provider": {
                        "type": "string",
                        "description": "限定来源 id，多个用逗号分隔：polyhaven, ambientcg, polypizza, sketchfab, cgbookcase, texturecan, sharetextures, kenney, smithsonian。省略表示全部来源。"
                    },
                    "kind": {
                        "type": "string",
                        "enum": ["all", "texture", "model"],
                        "default": "all",
                        "description": "资源类型：all / texture / model。"
                    },
                    "scope": {
                        "type": "string",
                        "enum": ["all", "catalog", "library"],
                        "default": "all",
                        "description": "检索范围：all（在线目录 + 本地资产库）、catalog（仅在线目录）、library（仅已下载到本地的资产）。"
                    },
                    "category": {
                        "type": "string",
                        "description": "按分类精确筛选（不区分大小写）。"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 50,
                        "default": 10,
                        "description": "返回结果数量（1–50，默认 10）。"
                    },
                    "page": {
                        "type": "integer",
                        "minimum": 1,
                        "default": 1,
                        "description": "页码，从 1 开始。"
                    },
                    "refresh": {
                        "type": "boolean",
                        "default": false,
                        "description": "是否强制访问来源站点刷新目录后再检索；默认使用本地缓存，速度更快。"
                    }
                }
            }
        }),
        json!({
            "name": "list_providers",
            "description": "列出 PolyForge 已接入的素材来源、支持的资源类型、许可、凭证状态、本地资产数量与目录缓存概况。",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "get_asset",
            "description": "获取指定在线素材的完整元数据，以及本地资产库中已下载的副本列表（含本地路径与版本）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "provider": {
                        "type": "string",
                        "description": "来源 id，例如 polyhaven、ambientcg、cgbookcase。"
                    },
                    "asset_id": {
                        "type": "string",
                        "description": "来源内的素材 id，例如 rock_boulder_dry 或 Concrete034。"
                    }
                },
                "required": ["provider", "asset_id"]
            }
        }),
        json!({
            "name": "get_asset_files",
            "description": "获取指定在线素材的可用文件清单：分辨率、文件分组、格式、文件数与大小，用于确定下载配置。只读，不会创建下载任务。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "provider": {
                        "type": "string",
                        "description": "来源 id。"
                    },
                    "asset_id": {
                        "type": "string",
                        "description": "来源内的素材 id。"
                    },
                    "kind": {
                        "type": "string",
                        "enum": ["texture", "model"],
                        "description": "可选；省略时从目录元数据自动推断。"
                    }
                },
                "required": ["provider", "asset_id"]
            }
        }),
        json!({
            "name": "search_library",
            "description": "只检索已下载到本地资产库的素材，可按关键词、来源、类型、分类筛选；返回本地版本（分辨率/格式/大小/目录）与本地详情入口。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "检索关键词，多个词以空格分隔；留空返回最近下载的本地资产。"
                    },
                    "provider": {
                        "type": "string",
                        "description": "限定来源 id（可逗号分隔多个）。"
                    },
                    "kind": {
                        "type": "string",
                        "enum": ["all", "texture", "model"],
                        "default": "all",
                        "description": "资源类型。"
                    },
                    "category": {
                        "type": "string",
                        "description": "按分类精确筛选。"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 50,
                        "default": 20,
                        "description": "返回结果数量（1–50，默认 20）。"
                    },
                    "page": {
                        "type": "integer",
                        "minimum": 1,
                        "default": 1,
                        "description": "页码，从 1 开始。"
                    }
                }
            }
        }),
        json!({
            "name": "get_library_asset",
            "description": "获取指定本地资产的完整详情：本地目录绝对路径、文件清单、MD5、贴图通道/模型文件、来源元数据与是否存在。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {
                        "type": "string",
                        "description": "本地资产 id，格式为 provider:asset_id:resolution:format；可从 search_assets / search_library 的 library_id 获取。"
                    }
                },
                "required": ["id"]
            }
        }),
    ]
}

fn initialize_result(params: &Value) -> Value {
    let requested = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or(DEFAULT_PROTOCOL_VERSION);
    let version = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
        requested
    } else {
        DEFAULT_PROTOCOL_VERSION
    };
    json!({
        "protocolVersion": version,
        "capabilities": {
            "tools": { "listChanged": false }
        },
        "serverInfo": {
            "name": "polyforge",
            "title": "PolyForge 素材检索",
            "version": env!("CARGO_PKG_VERSION")
        },
        "instructions": INSTRUCTIONS
    })
}

fn arg_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn required_str(args: &Value, key: &str) -> Result<String, String> {
    arg_str(args, key).ok_or_else(|| format!("缺少必填参数：{key}"))
}

fn arg_usize(args: &Value, key: &str) -> Result<Option<usize>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            if let Some(number) = value.as_u64() {
                return usize::try_from(number)
                    .map(Some)
                    .map_err(|_| format!("参数 {key} 超出范围"));
            }
            if let Some(text) = value.as_str() {
                if let Ok(number) = text.trim().parse::<usize>() {
                    return Ok(Some(number));
                }
            }
            Err(format!("参数 {key} 必须是非负整数"))
        }
    }
}

fn arg_bool(args: &Value, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(flag)) => Ok(Some(*flag)),
        Some(Value::String(text)) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Ok(Some(true)),
            "false" | "0" | "no" => Ok(Some(false)),
            _ => Err(format!("参数 {key} 必须是布尔值")),
        },
        Some(_) => Err(format!("参数 {key} 必须是布尔值")),
    }
}

fn build_search_params(
    args: &Value,
    scope: Option<&str>,
    default_limit: usize,
) -> Result<SearchParams, String> {
    let limit = arg_usize(args, "limit")?
        .unwrap_or(default_limit)
        .clamp(1, 50);
    let page = arg_usize(args, "page")?.unwrap_or(1).max(1);
    Ok(SearchParams {
        q: arg_str(args, "query").or_else(|| arg_str(args, "q")),
        scope: scope.map(ToOwned::to_owned).or_else(|| arg_str(args, "scope")),
        provider: arg_str(args, "provider"),
        kind: arg_str(args, "kind"),
        category: arg_str(args, "category"),
        limit: Some(limit),
        page: Some(page),
        refresh: arg_bool(args, "refresh")?,
    })
}

async fn call_tool(state: &AppState, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "search_assets" => {
            let params = build_search_params(args, None, 10)?;
            let response = search(state, &params).await.map_err(|e| e.message)?;
            serde_json::to_value(response).map_err(|e| e.to_string())
        }
        "search_library" => {
            let params = build_search_params(args, Some("library"), 20)?;
            let response = search(state, &params).await.map_err(|e| e.message)?;
            serde_json::to_value(response).map_err(|e| e.to_string())
        }
        "list_providers" => {
            let records = state.db.list_library_records().map_err(|e| format!("{e:#}"))?;
            let mut local_counts: HashMap<String, usize> = HashMap::new();
            for record in &records {
                *local_counts.entry(record.provider.clone()).or_insert(0) += 1;
            }
            let mut providers = Vec::new();
            for provider in state.providers.list() {
                let tex = state
                    .catalogs
                    .cached_snapshot(&provider.id, AssetKind::Texture);
                let models = state
                    .catalogs
                    .cached_snapshot(&provider.id, AssetKind::Model);
                let fetched_at = tex
                    .as_ref()
                    .map(|s| s.fetched_at)
                    .unwrap_or(0)
                    .max(models.as_ref().map(|s| s.fetched_at).unwrap_or(0));
                let stale = tex.as_ref().map(|s| s.stale).unwrap_or(false)
                    || models.as_ref().map(|s| s.stale).unwrap_or(false);
                let cached = tex.is_some() || models.is_some();
                let mut value = serde_json::to_value(&provider).map_err(|e| e.to_string())?;
                if let Value::Object(map) = &mut value {
                    map.insert(
                        "local_assets".to_string(),
                        json!(local_counts.get(&provider.id).copied().unwrap_or(0)),
                    );
                    map.insert(
                        "cached_catalog".to_string(),
                        json!({
                            "cached": cached,
                            "textures": tex.as_ref().map(|s| s.items.len()),
                            "models": models.as_ref().map(|s| s.items.len()),
                            "fetched_at": fetched_at,
                            "stale": stale
                        }),
                    );
                }
                providers.push(value);
            }
            Ok(json!({ "providers": providers }))
        }
        "get_asset" => {
            let provider = required_str(args, "provider")?;
            let asset_id = required_str(args, "asset_id")?;
            let detail = get_asset_detail(state, &provider, &asset_id)
                .await
                .map_err(|e| e.message)?;
            serde_json::to_value(detail).map_err(|e| e.to_string())
        }
        "get_asset_files" => {
            let provider = required_str(args, "provider")?;
            let asset_id = required_str(args, "asset_id")?;
            let kind = arg_str(args, "kind");
            let catalog = fetch_asset_files(state, &provider, &asset_id, kind.as_deref())
                .await
                .map_err(|e| e.message)?;
            serde_json::to_value(catalog).map_err(|e| e.to_string())
        }
        "get_library_asset" => {
            let id = arg_str(args, "id")
                .or_else(|| arg_str(args, "library_id"))
                .ok_or_else(|| "缺少必填参数：id".to_string())?;
            let detail = get_local_asset_detail(state, &id).map_err(|e| e.message)?;
            serde_json::to_value(detail).map_err(|e| e.to_string())
        }
        _ => Err(format!("未知工具：{name}")),
    }
}

fn json_response(status: StatusCode, body: Value) -> Response {
    let mut response = (status, Json(body)).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn jsonrpc_result(status: StatusCode, id: Value, result: Value) -> Response {
    json_response(
        status,
        json!({ "jsonrpc": "2.0", "id": id, "result": result }),
    )
}

fn jsonrpc_error(status: StatusCode, id: Value, code: i64, message: &str) -> Response {
    json_response(
        status,
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message }
        }),
    )
}

async fn handle_tool_call(state: &AppState, params: &Value) -> Result<Value, (i64, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| (-32602, "Invalid params: 缺少工具名 name".to_string()))?;
    if !tool_names().contains(&name) {
        return Err((-32602, format!("Unknown tool: {name}")));
    }
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    if !args.is_object() {
        return Err((-32602, "Invalid params: arguments 必须是对象".to_string()));
    }
    match call_tool(state, name, &args).await {
        Ok(value) => {
            let text = serde_json::to_string(&value).unwrap_or_else(|_| "{}".to_string());
            Ok(json!({
                "content": [{ "type": "text", "text": text }],
                "structuredContent": value,
                "isError": false
            }))
        }
        Err(message) => Ok(json!({
            "content": [{ "type": "text", "text": format!("工具执行失败：{message}") }],
            "isError": true
        })),
    }
}

fn tool_result_count(result: &Value) -> Option<usize> {
    let structured = result.get("structuredContent")?;
    if let Some(total) = structured.get("total").and_then(Value::as_u64) {
        return Some(total as usize);
    }
    for key in ["providers", "tools"] {
        if let Some(items) = structured.get(key).and_then(Value::as_array) {
            return Some(items.len());
        }
    }
    if structured
        .as_object()
        .map(|object| !object.is_empty())
        .unwrap_or(false)
    {
        return Some(1);
    }
    None
}

fn tool_error_text(result: &Value) -> Option<String> {
    if !result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return None;
    }
    result
        .pointer("/content/0/text")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .or_else(|| Some("工具执行失败".to_string()))
}

/// MCP Streamable HTTP endpoint (stateless, single JSON response per POST).
pub async fn mcp_post(State(state): State<AppState>, body: Bytes) -> Response {
    let value: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            let message = "Parse error: 请求体不是合法 JSON";
            return attach_meta(
                jsonrpc_error(StatusCode::BAD_REQUEST, Value::Null, -32700, message),
                ExternalCallMeta::new("MCP JSON-RPC").with_error(message),
            );
        }
    };
    if !value.is_object() {
        let message = "Invalid Request: 仅支持单个 JSON-RPC 请求对象";
        return attach_meta(
            jsonrpc_error(StatusCode::BAD_REQUEST, Value::Null, -32600, message),
            ExternalCallMeta::new("MCP JSON-RPC").with_error(message),
        );
    }
    let id = value.get("id").cloned();
    let Some(method) = value.get("method").and_then(Value::as_str) else {
        let message = "Invalid Request: 缺少 method";
        return attach_meta(
            jsonrpc_error(
                StatusCode::BAD_REQUEST,
                id.unwrap_or(Value::Null),
                -32600,
                message,
            ),
            ExternalCallMeta::new("MCP JSON-RPC").with_error(message),
        );
    };

    let params = value.get("params").cloned().unwrap_or(Value::Null);
    let action = if method == "tools/call" {
        let tool = params
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or("unknown");
        format!("mcp.tools/call · {tool}")
    } else {
        format!("mcp.{method}")
    };

    // JSON-RPC notifications (no id) receive 202 Accepted with no body.
    let Some(id) = id else {
        return attach_meta(
            StatusCode::ACCEPTED.into_response(),
            ExternalCallMeta::new(action),
        );
    };

    let outcome: Result<Value, (i64, String)> = match method {
        "initialize" => Ok(initialize_result(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_definitions() })),
        "tools/call" => handle_tool_call(&state, &params).await,
        other => Err((-32601, format!("Method not found: {other}"))),
    };
    match outcome {
        Ok(result) => {
            let mut meta = ExternalCallMeta::new(action);
            if method == "tools/list" {
                meta.result_count = result
                    .get("tools")
                    .and_then(Value::as_array)
                    .map(Vec::len);
            } else if method == "tools/call" {
                if let Some(error) = tool_error_text(&result) {
                    meta.error = Some(error);
                } else {
                    meta.result_count = tool_result_count(&result);
                }
            }
            attach_meta(jsonrpc_result(StatusCode::OK, id, result), meta)
        }
        Err((code, message)) => attach_meta(
            jsonrpc_error(StatusCode::OK, id, code, &message),
            ExternalCallMeta::new(action).with_error(message),
        ),
    }
}

/// Streamable HTTP GET is optional; this stateless server does not open a
/// standalone SSE stream and answers 405 as allowed by the MCP spec.
pub async fn mcp_get() -> Response {
    let mut response = StatusCode::METHOD_NOT_ALLOWED.into_response();
    response
        .headers_mut()
        .insert(header::ALLOW, HeaderValue::from_static("POST, OPTIONS"));
    response
}

pub async fn mcp_delete() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_definitions_match_names_and_schema() {
        let defs = tool_definitions();
        let names: Vec<&str> = defs
            .iter()
            .filter_map(|d| d.get("name").and_then(Value::as_str))
            .collect();
        assert_eq!(names, tool_names());
        for def in &defs {
            assert!(def.get("description").and_then(Value::as_str).is_some());
            assert_eq!(
                def.pointer("/inputSchema/type").and_then(Value::as_str),
                Some("object")
            );
            assert!(def
                .pointer("/inputSchema/properties")
                .map(Value::is_object)
                .unwrap_or(false));
        }
        let files_required = defs
            .iter()
            .find(|d| d.get("name").and_then(Value::as_str) == Some("get_asset_files"))
            .and_then(|d| d.pointer("/inputSchema/required"))
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(files_required.len(), 2);
    }

    #[test]
    fn initialize_negotiates_protocol_version() {
        let latest = initialize_result(&json!({ "protocolVersion": "2025-06-18" }));
        assert_eq!(
            latest.get("protocolVersion").and_then(Value::as_str),
            Some("2025-06-18")
        );
        assert_eq!(
            latest.pointer("/serverInfo/name").and_then(Value::as_str),
            Some("polyforge")
        );
        let fallback = initialize_result(&json!({ "protocolVersion": "1999-01-01" }));
        assert_eq!(
            fallback.get("protocolVersion").and_then(Value::as_str),
            Some(DEFAULT_PROTOCOL_VERSION)
        );
        let missing = initialize_result(&json!({}));
        assert_eq!(
            missing.get("protocolVersion").and_then(Value::as_str),
            Some(DEFAULT_PROTOCOL_VERSION)
        );
    }

    #[test]
    fn argument_parsers_validate_types() {
        let args = json!({"limit": "12", "page": 3, "refresh": "true"});
        assert_eq!(arg_usize(&args, "limit").unwrap(), Some(12));
        assert_eq!(arg_usize(&args, "page").unwrap(), Some(3));
        assert_eq!(arg_bool(&args, "refresh").unwrap(), Some(true));
        assert!(arg_usize(&json!({"limit": -1}), "limit").is_err());
        assert!(arg_bool(&json!({"refresh": "maybe"}), "refresh").is_err());
        let params = build_search_params(&json!({"query": "brick", "provider": "ambientcg", "limit": 999}), Some("library"), 20).unwrap();
        assert_eq!(params.scope.as_deref(), Some("library"));
        assert_eq!(params.limit, Some(50));
        assert_eq!(params.q.as_deref(), Some("brick"));
    }

    #[test]
    fn tool_results_expose_counts_and_soft_errors() {
        let search = json!({
            "content": [{ "type": "text", "text": "{}" }],
            "structuredContent": { "total": 244, "returned": 3, "results": [] },
            "isError": false
        });
        assert_eq!(tool_result_count(&search), Some(244));
        assert!(tool_error_text(&search).is_none());

        let providers = json!({
            "structuredContent": { "providers": [{}, {}, {}] },
            "isError": false
        });
        assert_eq!(tool_result_count(&providers), Some(3));

        let detail = json!({
            "structuredContent": { "provider": "polyhaven", "asset_id": "ArmChair_01" },
            "isError": false
        });
        assert_eq!(tool_result_count(&detail), Some(1));

        let failure = json!({
            "content": [{ "type": "text", "text": "工具执行失败：缺少必填参数：provider" }],
            "isError": true
        });
        assert_eq!(tool_result_count(&failure), None);
        assert_eq!(
            tool_error_text(&failure).as_deref(),
            Some("工具执行失败：缺少必填参数：provider")
        );
    }
}