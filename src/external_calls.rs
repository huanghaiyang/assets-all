use axum::http::HeaderMap;
use axum::response::Response;
use serde::{Deserialize, Serialize};

/// Header every external REST / MCP request must carry to declare who is calling.
pub const CALLER_HEADER: &str = "x-polyforge-caller";
pub const CALLER_HEADER_DISPLAY: &str = "X-PolyForge-Caller";
pub const MAX_CALLER_CHARS: usize = 64;
pub const MAX_STORED_CALLS: usize = 5000;
/// Shown in the call log when a request arrives without a usable caller header.
pub const UNDECLARED_CALLER: &str = "（未声明调用方）";

/// One persisted row of the external call log (`external_calls` table).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExternalCallLog {
    #[serde(default)]
    pub id: i64,
    pub ts: i64,
    pub caller: String,
    /// `rest` or `mcp`.
    pub transport: String,
    pub method: String,
    pub path: String,
    pub action: String,
    #[serde(default)]
    pub query: Option<String>,
    pub status: i64,
    pub ok: bool,
    pub duration_ms: i64,
    #[serde(default)]
    pub result_count: Option<i64>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

impl ExternalCallLog {
    /// Builds an insertable record (`id` is ignored by the database insert).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        caller: impl Into<String>,
        transport: impl Into<String>,
        method: impl Into<String>,
        path: impl Into<String>,
        action: impl Into<String>,
    ) -> Self {
        Self {
            id: 0,
            ts: 0,
            caller: caller.into(),
            transport: transport.into(),
            method: method.into(),
            path: path.into(),
            action: action.into(),
            query: None,
            status: 200,
            ok: true,
            duration_ms: 0,
            result_count: None,
            user_agent: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct CallerStat {
    pub caller: String,
    pub count: usize,
    pub last_ts: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ExternalCallStats {
    pub total: usize,
    pub ok: usize,
    pub failed: usize,
    pub rest_calls: usize,
    pub mcp_calls: usize,
    pub caller_count: usize,
    pub callers: Vec<CallerStat>,
}

/// Optional details attached by handlers to the response so the external guard
/// can persist semantic metadata (operation label, result count, soft error).
#[derive(Debug, Clone, Default)]
pub struct ExternalCallMeta {
    pub action: Option<String>,
    pub result_count: Option<usize>,
    pub error: Option<String>,
}

impl ExternalCallMeta {
    pub fn new(action: impl Into<String>) -> Self {
        Self {
            action: Some(action.into()),
            ..Self::default()
        }
    }

    pub fn with_result_count(mut self, count: usize) -> Self {
        self.result_count = Some(count);
        self
    }

    pub fn with_error(mut self, message: impl Into<String>) -> Self {
        self.error = Some(message.into());
        self
    }
}

pub fn attach_meta(mut response: Response, meta: ExternalCallMeta) -> Response {
    response.extensions_mut().insert(meta);
    response
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallerHeaderError {
    Missing,
    Invalid(&'static str),
}

impl CallerHeaderError {
    pub fn message(&self) -> String {
        let hint = format!(
            "请在请求头 {CALLER_HEADER_DISPLAY} 中明确声明调用方（ASCII 名称，1–{MAX_CALLER_CHARS} 个字符，例如 doubao、claude-code、my-script）"
        );
        match self {
            Self::Missing => format!("缺少调用方身份：{hint}。"),
            Self::Invalid(reason) => format!("调用方身份无效：{reason}。{hint}。"),
        }
    }
}

/// Normalize and validate a caller name. Accepts ASCII names such as
/// `doubao`, `claude-code`, `my-script/1.2`, `Trae CN`.
pub fn normalize_caller(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("调用方身份不能为空");
    }
    if trimmed.chars().any(char::is_control) {
        return Err("包含非法控制字符");
    }
    let collapsed = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > MAX_CALLER_CHARS {
        return Err("调用方身份最长 64 个字符");
    }
    if !collapsed.chars().any(|c| c.is_ascii_alphanumeric()) {
        return Err("至少需要包含一个字母或数字");
    }
    let allowed = collapsed.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(
                c,
                ' ' | '_' | '-' | '.' | '/' | ':' | '@' | '+' | '(' | ')' | '[' | ']'
            )
    });
    if !allowed {
        return Err("包含不支持的字符（仅支持 ASCII 字母、数字与 _ - . / : @ + ( ) [ ] 空格）");
    }
    Ok(collapsed)
}

/// Reads and validates the mandatory caller identity header.
pub fn extract_caller(headers: &HeaderMap) -> Result<String, CallerHeaderError> {
    let Some(value) = headers.get(CALLER_HEADER) else {
        return Err(CallerHeaderError::Missing);
    };
    let raw = value
        .to_str()
        .map_err(|_| CallerHeaderError::Invalid("身份头只能包含 ASCII 可见字符"))?;
    normalize_caller(raw).map_err(CallerHeaderError::Invalid)
}

/// Keeps log text single-line, printable and bounded.
pub fn sanitize_log_text(input: &str, max_chars: usize) -> Option<String> {
    let cleaned: String = input
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let total = trimmed.chars().count();
    let mut out: String = trimmed.chars().take(max_chars).collect();
    if total > max_chars {
        out.push('…');
    }
    Some(out)
}

/// Query string prepared for storage: bounded to 240 chars, no control chars.
pub fn query_for_log(raw_query: &str) -> Option<String> {
    let raw = raw_query.trim().trim_start_matches('?');
    sanitize_log_text(raw, 240)
}

/// Default human-readable action label derived from an external REST path.
pub fn rest_action(path: &str) -> &'static str {
    match path {
        "/api/search" => "检索",
        "/api/providers" => "来源列表",
        "/api/external/manifest" => "能力清单",
        "/mcp" => "MCP",
        _ if path.starts_with("/api/assets/") && path.ends_with("/files") => "文件清单",
        _ if path.starts_with("/api/assets/") => "素材详情",
        _ if path.starts_with("/api/local-assets/") => "本地资产详情",
        _ => "外部检索",
    }
}

pub fn transport_for_path(path: &str) -> &'static str {
    if path == "/mcp" {
        "mcp"
    } else {
        "rest"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn normalize_caller_accepts_clear_identities() {
        assert_eq!(normalize_caller("doubao").unwrap(), "doubao");
        assert_eq!(normalize_caller("  claude-code  ").unwrap(), "claude-code");
        assert_eq!(normalize_caller("my_script/1.2").unwrap(), "my_script/1.2");
        assert_eq!(normalize_caller("Trae   CN").unwrap(), "Trae CN");
        assert_eq!(
            normalize_caller("agent (windows):build@2").unwrap(),
            "agent (windows):build@2"
        );
    }

    #[test]
    fn normalize_caller_rejects_missing_or_unclear_values() {
        assert!(normalize_caller("").is_err());
        assert!(normalize_caller("   ").is_err());
        assert!(normalize_caller("---").is_err());
        assert!(normalize_caller("a\nb").is_err());
        assert!(normalize_caller("bad$name").is_err());
        assert!(normalize_caller(&"a".repeat(MAX_CALLER_CHARS + 1)).is_err());
        assert_eq!(
            normalize_caller(&"a".repeat(MAX_CALLER_CHARS)).unwrap().len(),
            MAX_CALLER_CHARS
        );
    }

    #[test]
    fn extract_caller_requires_header() {
        let mut headers = HeaderMap::new();
        assert_eq!(extract_caller(&headers), Err(CallerHeaderError::Missing));
        headers.insert(CALLER_HEADER, HeaderValue::from_static("  "));
        assert!(matches!(
            extract_caller(&headers),
            Err(CallerHeaderError::Invalid(_))
        ));
        headers.insert(CALLER_HEADER, HeaderValue::from_static("doubao"));
        assert_eq!(extract_caller(&headers).unwrap(), "doubao");
    }

    #[test]
    fn log_text_is_single_line_and_bounded() {
        let cleaned = sanitize_log_text("a\nb\tc", 40).unwrap();
        assert_eq!(cleaned, "a b c");
        assert!(sanitize_log_text("   ", 40).is_none());
        let long = sanitize_log_text(&"x".repeat(30), 10).unwrap();
        assert_eq!(long.chars().count(), 11);
        assert!(long.ends_with('…'));
        assert_eq!(query_for_log("?q=brick%20wall&limit=5").unwrap(), "q=brick%20wall&limit=5");
    }

    #[test]
    fn actions_and_transport_cover_external_routes() {
        assert_eq!(rest_action("/api/search"), "检索");
        assert_eq!(rest_action("/api/providers"), "来源列表");
        assert_eq!(rest_action("/api/assets/polyhaven/ArmChair_01"), "素材详情");
        assert_eq!(
            rest_action("/api/assets/polyhaven/ArmChair_01/files"),
            "文件清单"
        );
        assert_eq!(rest_action("/api/local-assets/abc"), "本地资产详情");
        assert_eq!(rest_action("/api/external/manifest"), "能力清单");
        assert_eq!(transport_for_path("/mcp"), "mcp");
        assert_eq!(transport_for_path("/api/search"), "rest");
    }
}