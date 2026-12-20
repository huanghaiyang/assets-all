use crate::config::{poly_pizza_api_key, unix_now, AppConfig, Paths};
use crate::db::Db;
use crate::models::*;
use crate::providers::sanitize_relative_path;
use anyhow::Result;
use futures_util::StreamExt;
use md5::{Digest, Md5};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

const MAX_ATTEMPTS: usize = 3;
const HASH_CHUNK: usize = 128 * 1024;

/// A small dynamic concurrency gate. `set_max` takes effect for queued jobs
/// without restarting the application.
pub struct DynamicGate {
    active: Mutex<usize>,
    max: AtomicUsize,
}

pub struct GatePermit {
    gate: Arc<DynamicGate>,
}

impl DynamicGate {
    pub fn new(max: usize) -> Arc<Self> {
        Arc::new(Self {
            active: Mutex::new(0),
            max: AtomicUsize::new(max.clamp(1, 6)),
        })
    }

    pub fn set_max(&self, max: usize) {
        self.max.store(max.clamp(1, 6), Ordering::SeqCst);
    }

    pub async fn acquire(self: &Arc<Self>, cancel: &CancellationToken) -> Option<GatePermit> {
        loop {
            {
                let mut active = self.active.lock().unwrap();
                if *active < self.max.load(Ordering::SeqCst) {
                    *active += 1;
                    return Some(GatePermit {
                        gate: Arc::clone(self),
                    });
                }
            }
            tokio::select! {
                _ = cancel.cancelled() => return None,
                _ = tokio::time::sleep(Duration::from_millis(60)) => {}
            }
        }
    }
}

impl Drop for GatePermit {
    fn drop(&mut self) {
        if let Ok(mut active) = self.gate.active.lock() {
            *active = active.saturating_sub(1);
        }
    }
}

pub struct JobRuntime {
    pub cancel: CancellationToken,
    completed_bytes: AtomicU64,
    active_file_bytes: AtomicU64,
    completed_files: AtomicUsize,
    current_file: RwLock<Option<String>>,
    started_at: Mutex<Option<Instant>>,
}

impl JobRuntime {
    fn new() -> Self {
        Self {
            cancel: CancellationToken::new(),
            completed_bytes: AtomicU64::new(0),
            active_file_bytes: AtomicU64::new(0),
            completed_files: AtomicUsize::new(0),
            current_file: RwLock::new(None),
            started_at: Mutex::new(None),
        }
    }

    fn downloaded(&self) -> u64 {
        self.completed_bytes
            .load(Ordering::SeqCst)
            .saturating_add(self.active_file_bytes.load(Ordering::SeqCst))
    }

    fn completed_files(&self) -> usize {
        self.completed_files.load(Ordering::SeqCst)
    }

    fn set_current(&self, value: Option<String>) {
        *self.current_file.write().unwrap() = value;
    }

    fn current(&self) -> Option<String> {
        self.current_file.read().unwrap().clone()
    }

    fn speed_bps(&self, downloaded: u64) -> u64 {
        if downloaded == 0 {
            return 0;
        }
        let started = *self.started_at.lock().unwrap();
        match started {
            Some(instant) => {
                let elapsed = instant.elapsed().as_secs_f64();
                if elapsed < 0.6 {
                    0
                } else {
                    (downloaded as f64 / elapsed) as u64
                }
            }
            None => 0,
        }
    }
}

pub struct JobManager {
    db: Arc<Db>,
    paths: Paths,
    config: Arc<RwLock<AppConfig>>,
    http: reqwest::Client,
    download_client: reqwest::Client,
    gate: Arc<DynamicGate>,
    runtimes: RwLock<HashMap<String, Arc<JobRuntime>>>,
}

enum JobFailure {
    Cancelled,
    Failed(String),
}

enum FileError {
    Cancelled,
    Failed(String),
}

struct DownloadedFile {
    size: u64,
    md5: String,
}

impl JobManager {
    pub fn new(
        db: Arc<Db>,
        paths: Paths,
        config: Arc<RwLock<AppConfig>>,
        http: reqwest::Client,
        download_client: reqwest::Client,
        max_concurrency: usize,
    ) -> Self {
        cleanup_staging(&paths);
        Self {
            db,
            paths,
            config,
            http,
            download_client,
            gate: DynamicGate::new(max_concurrency),
            runtimes: RwLock::new(HashMap::new()),
        }
    }

    pub fn set_max_concurrency(&self, max: usize) {
        self.gate.set_max(max);
    }

    /// Resolve non-secret auth references (persisted with job files) into request headers
    /// at download time, so API keys never end up in job JSON or API responses.
    fn auth_headers(&self, auth_kind: Option<&str>) -> Vec<(String, String)> {
        match auth_kind {
            Some("polypizza") => {
                let cfg = self.config.read().unwrap();
                match poly_pizza_api_key(&cfg) {
                    Some(key) => vec![("x-auth-token".to_string(), key)],
                    None => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }

    fn decorate(&self, mut job: DownloadJob) -> DownloadJob {
        if job.is_active() {
            let rt = self.runtimes.read().unwrap().get(&job.id).cloned();
            if let Some(rt) = rt {
                let raw_downloaded = rt.downloaded();
                job.downloaded_bytes = if job.total_bytes > 0 {
                    raw_downloaded.min(job.total_bytes)
                } else {
                    raw_downloaded
                };
                job.completed_files = rt.completed_files().min(job.total_files);
                job.current_file = rt.current();
                job.speed_bps = if job.status == "running" {
                    rt.speed_bps(job.downloaded_bytes)
                } else {
                    0
                };
            }
        } else {
            job.speed_bps = 0;
        }
        job
    }

    pub fn list_views(&self, limit: usize) -> Result<Vec<DownloadJob>> {
        let jobs = self.db.list_jobs(limit)?;
        Ok(jobs.into_iter().map(|j| self.decorate(j)).collect())
    }

    pub fn get_view(&self, id: &str) -> Result<Option<DownloadJob>> {
        Ok(self.db.get_job(id)?.map(|j| self.decorate(j)))
    }

    pub fn enqueue(self: &Arc<Self>, job: DownloadJob) -> Result<()> {
        self.db.insert_job(&job)?;
        let rt = Arc::new(JobRuntime::new());
        self.runtimes
            .write()
            .unwrap()
            .insert(job.id.clone(), Arc::clone(&rt));
        let mgr = Arc::clone(self);
        tokio::spawn(async move {
            run_job(mgr, job, rt).await;
        });
        Ok(())
    }

    pub fn cancel(&self, job_id: &str) -> bool {
        let rt = self.runtimes.read().unwrap().get(job_id).cloned();
        if let Some(rt) = rt {
            rt.cancel.cancel();
            true
        } else {
            false
        }
    }

    pub fn cleanup_job_dir(&self, job_id: &str) {
        if job_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            let _ = fs::remove_dir_all(self.paths.staging_dir().join(job_id));
        }
    }
}

fn cleanup_staging(paths: &Paths) {
    let staging = paths.staging_dir();
    if let Ok(entries) = fs::read_dir(&staging) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let _ = fs::remove_dir_all(&path);
            } else {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

fn part_path(dest: &Path) -> PathBuf {
    let mut os = dest.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

async fn retry_wait(rt: &JobRuntime, attempt: usize) -> Result<(), FileError> {
    if attempt >= MAX_ATTEMPTS {
        return Ok(());
    }
    tokio::select! {
        _ = rt.cancel.cancelled() => Err(FileError::Cancelled),
        _ = tokio::time::sleep(Duration::from_millis(600 * attempt as u64)) => Ok(()),
    }
}

fn subtract_active(rt: &JobRuntime, counted: &mut u64, amount: u64) {
    let value = (*counted).min(amount);
    if value > 0 {
        rt.active_file_bytes.fetch_sub(value, Ordering::SeqCst);
        *counted -= value;
    }
}

fn reset_active(rt: &JobRuntime, counted: &mut u64) {
    let value = *counted;
    if value > 0 {
        rt.active_file_bytes.fetch_sub(value, Ordering::SeqCst);
        *counted = 0;
    }
}

fn add_active(rt: &JobRuntime, counted: &mut u64, amount: u64) {
    if amount > 0 {
        rt.active_file_bytes.fetch_add(amount, Ordering::SeqCst);
        *counted += amount;
    }
}

async fn download_one_file(
    client: &reqwest::Client,
    jf: &JobFile,
    staging: &Path,
    rt: &JobRuntime,
    auth_headers: &[(String, String)],
) -> Result<DownloadedFile, FileError> {
    let dest = staging.join(&jf.rel_path);
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| FileError::Failed(format!("无法创建目录：{e}")))?;
    }
    let part = part_path(&dest);
    let expected_size = jf.size;
    let expected_md5 = jf.md5.trim().to_ascii_lowercase();

    // A fresh file always starts with zero active progress. Bytes retained in a
    // `.part` file from a previous attempt are counted when they are hashed.
    rt.active_file_bytes.store(0, Ordering::SeqCst);
    let mut counted: u64 = 0;
    let mut last_error = String::from("未知错误");

    for attempt in 1..=MAX_ATTEMPTS {
        if rt.cancel.is_cancelled() {
            return Err(FileError::Cancelled);
        }

        let existing = match tokio::fs::metadata(&part).await {
            Ok(meta) => meta.len(),
            Err(_) => 0,
        };
        if expected_size > 0 && existing > expected_size {
            let _ = tokio::fs::remove_file(&part).await;
        }
        let existing = match tokio::fs::metadata(&part).await {
            Ok(meta) => meta.len(),
            Err(_) => 0,
        };
        let mut resume_from = if expected_size > 0 && existing > expected_size {
            0
        } else {
            existing
        };

        // Hash already-downloaded bytes so a resumed transfer can still be verified.
        let mut hasher = Md5::new();
        if resume_from > 0 {
            match tokio::fs::File::open(&part).await {
                Ok(mut file) => {
                    let mut buf = vec![0u8; HASH_CHUNK];
                    let mut ok = true;
                    loop {
                        if rt.cancel.is_cancelled() {
                            return Err(FileError::Cancelled);
                        }
                        match file.read(&mut buf).await {
                            Ok(0) => break,
                            Ok(n) => hasher.update(&buf[..n]),
                            Err(_) => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if !ok {
                        resume_from = 0;
                        hasher = Md5::new();
                    }
                }
                Err(_) => {
                    resume_from = 0;
                }
            }
        }

        // Align the shared progress counter with the bytes now present in `.part`.
        if resume_from > counted {
            let delta = resume_from - counted;
            add_active(rt, &mut counted, delta);
        } else if resume_from < counted {
            let delta = counted - resume_from;
            subtract_active(rt, &mut counted, delta);
        }

        let mut request = client.get(&jf.url);
        for (name, value) in auth_headers {
            request = request.header(name.as_str(), value.as_str());
        }
        if let Some(referer) = jf.referer.as_deref().filter(|v| !v.is_empty()) {
            request = request.header(reqwest::header::REFERER, referer);
        }
        if resume_from > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={resume_from}-"));
        }

        let resp = match request.send().await {
            Ok(resp) => resp,
            Err(e) => {
                last_error = format!("请求失败：{e}");
                retry_wait(rt, attempt).await?;
                continue;
            }
        };

        let status = resp.status();
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && resume_from > 0 {
            let _ = tokio::fs::remove_file(&part).await;
            reset_active(rt, &mut counted);
            last_error = "断点续传位置无效，重新下载".to_string();
            retry_wait(rt, attempt).await?;
            continue;
        }
        if !status.is_success() {
            last_error = format!("服务器返回 HTTP {}", status.as_u16());
            retry_wait(rt, attempt).await?;
            continue;
        }

        let append = status == reqwest::StatusCode::PARTIAL_CONTENT && resume_from > 0;
        let mut written: u64;
        if append {
            written = resume_from;
        } else {
            // Server sent the full body (ignored Range, or this is a fresh request).
            reset_active(rt, &mut counted);
            hasher = Md5::new();
            written = 0;
        }

        let mut file = if append {
            tokio::fs::OpenOptions::new()
                .append(true)
                .open(&part)
                .await
        } else {
            tokio::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&part)
                .await
        }
        .map_err(|e| FileError::Failed(format!("无法写入本地文件：{e}")))?;

        let mut stream = resp.bytes_stream();
        let mut stream_error: Option<String> = None;
        loop {
            let next = tokio::select! {
                _ = rt.cancel.cancelled() => {
                    drop(file);
                    return Err(FileError::Cancelled);
                }
                next = stream.next() => next,
            };
            let Some(chunk_result) = next else {
                break;
            };
            let chunk = match chunk_result {
                Ok(c) => c,
                Err(e) => {
                    stream_error = Some(format!("传输中断：{e}"));
                    break;
                }
            };
            if let Err(e) = file.write_all(&chunk).await {
                stream_error = Some(format!("写入文件失败：{e}"));
                break;
            }
            hasher.update(&chunk);
            let n = chunk.len() as u64;
            written = written.saturating_add(n);
            add_active(rt, &mut counted, n);
        }
        let _ = file.flush().await;
        drop(file);

        if let Some(err) = stream_error {
            // Keep the partial file and resume from it on the next attempt.
            last_error = err;
            retry_wait(rt, attempt).await?;
            continue;
        }

        let digest = hex::encode(hasher.finalize());

        if expected_size > 0 && written != expected_size {
            last_error = format!(
                "文件大小不匹配（期望 {} 字节，实际 {} 字节）",
                expected_size, written
            );
            if written > expected_size {
                let _ = tokio::fs::remove_file(&part).await;
                reset_active(rt, &mut counted);
            }
            retry_wait(rt, attempt).await?;
            continue;
        }

        if !expected_md5.is_empty() && digest != expected_md5 {
            last_error = format!("MD5 校验失败（期望 {expected_md5}，实际 {digest}）");
            let _ = tokio::fs::remove_file(&part).await;
            reset_active(rt, &mut counted);
            retry_wait(rt, attempt).await?;
            continue;
        }

        if tokio::fs::rename(&part, &dest).await.is_err() {
            let _ = tokio::fs::remove_file(&dest).await;
            tokio::fs::rename(&part, &dest)
                .await
                .map_err(|e| FileError::Failed(format!("重命名文件失败：{e}")))?;
        }
        return Ok(DownloadedFile {
            size: written,
            md5: if digest.is_empty() { expected_md5 } else { digest },
        });
    }

    Err(FileError::Failed(format!(
        "重试 {MAX_ATTEMPTS} 次后仍失败：{last_error}"
    )))
}

enum ExtractError {
    Cancelled,
    Failed(String),
}

/// Infer a library channel/group id from an extracted file's relative path.
fn infer_archive_group(rel_path: &str, kind: AssetKind, fallback: &str) -> String {
    let lower = rel_path.replace('\\', "/").to_ascii_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("").to_string();
    if matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "png" | "webp" | "tga" | "bmp" | "exr" | "tif" | "tiff" | "hdr"
    ) {
        if lower.contains("normalgl") || lower.contains("nor_gl") || lower.contains("normal_gl") || lower.contains("normal-opengl") {
            return "nor_gl".to_string();
        }
        if lower.contains("normaldx") || lower.contains("nor_dx") || lower.contains("normal_dx") || lower.contains("normal-directx") {
            return "nor_dx".to_string();
        }
        if lower.contains("ambientocclusion")
            || lower.contains("ambient_occlusion")
            || lower.contains("ambient-occlusion")
            || lower.contains("occlusion")
            || lower.contains("_ao")
            || lower.contains("-ao")
        {
            return "ao".to_string();
        }
        if lower.contains("roughness") || lower.contains("rough") {
            return "rough".to_string();
        }
        if lower.contains("metalness") || lower.contains("metallic") || lower.contains("metal") {
            return "metal".to_string();
        }
        if lower.contains("displacement") || lower.contains("disp") || lower.contains("height") {
            return "displacement".to_string();
        }
        if lower.contains("basecolor")
            || lower.contains("base_color")
            || lower.contains("albedo")
            || lower.contains("diffuse")
            || lower.contains("color")
        {
            return "diffuse".to_string();
        }
        if lower.contains("emissive") || lower.contains("emission") {
            return "emissive".to_string();
        }
        if lower.contains("opacity") || lower.contains("alpha") {
            return "alpha".to_string();
        }
        if lower.contains("specular") || lower.contains("_spec") {
            return "spec".to_string();
        }
        if lower.contains("bump") {
            return "bump".to_string();
        }
        if lower.contains("normal") {
            return "nor_gl".to_string();
        }
        return "preview".to_string();
    }
    if kind == AssetKind::Model {
        match ext.as_str() {
            "gltf" | "glb" | "bin" => return "gltf".to_string(),
            "obj" => return "obj".to_string(),
            "fbx" => return "fbx".to_string(),
            "blend" => return "blend".to_string(),
            "usd" | "usdc" | "usda" | "usdz" => return "usd".to_string(),
            "mtl" => return "mtl".to_string(),
            _ => {}
        }
    }
    match ext.as_str() {
        "blend" | "usdc" | "usda" | "usdz" | "mtlx" | "tres" => "source".to_string(),
        _ => fallback.to_string(),
    }
}

fn extract_archive_blocking(
    jf: &JobFile,
    plan: &ArchivePlan,
    kind: AssetKind,
    staging: &Path,
    cancel: &CancellationToken,
) -> Result<Vec<StoredLocalFile>, ExtractError> {
    use std::io::{Read, Write};

    let archive_path = staging.join(&jf.rel_path);
    let file = fs::File::open(&archive_path)
        .map_err(|e| ExtractError::Failed(format!("无法打开压缩包：{e}")))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| ExtractError::Failed(format!("压缩包格式无效：{e}")))?;

    let keep: Vec<String> = plan
        .keep_extensions
        .iter()
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let strip = plan.strip_components;
    let fallback = jf.group.clone();
    let parent_prefix = Path::new(&jf.rel_path)
        .parent()
        .and_then(|p| p.to_str())
        .map(|s| s.replace('\\', "/"))
        .filter(|s| !s.is_empty());

    let mut stored: Vec<StoredLocalFile> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    for idx in 0..archive.len() {
        if cancel.is_cancelled() {
            return Err(ExtractError::Cancelled);
        }
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| ExtractError::Failed(format!("读取压缩包条目失败：{e}")))?;
        if entry.is_dir() {
            continue;
        }
        // Reject absolute paths and `..` traversal.
        if entry.enclosed_name().is_none() {
            continue;
        }
        let raw_name = entry.name().replace('\\', "/");
        let parts: Vec<&str> = raw_name.split('/').filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            continue;
        }
        if parts
            .iter()
            .any(|p| p.starts_with('.') || p.eq_ignore_ascii_case("__MACOSX"))
        {
            continue;
        }
        let rel_inner = if strip > 0 {
            if parts.len() <= strip {
                continue;
            }
            parts[strip..].join("/")
        } else {
            parts.join("/")
        };
        let Ok(safe_inner) = sanitize_relative_path(&rel_inner) else {
            continue;
        };
        let entry_ext = Path::new(&safe_inner)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !keep.is_empty() && !keep.iter().any(|k| k == &entry_ext) {
            continue;
        }
        let rel_path = match &parent_prefix {
            Some(prefix) => format!("{prefix}/{safe_inner}"),
            None => safe_inner.clone(),
        };
        if !seen.insert(rel_path.clone()) {
            return Err(ExtractError::Failed(format!(
                "压缩包内文件路径冲突：{rel_path}"
            )));
        }
        let dest = staging.join(&rel_path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| ExtractError::Failed(format!("无法创建解压目录：{e}")))?;
        }
        let part = part_path(&dest);
        let mut out = fs::File::create(&part)
            .map_err(|e| ExtractError::Failed(format!("无法写入解压文件：{e}")))?;
        let mut hasher = Md5::new();
        let mut buf = vec![0u8; 256 * 1024];
        let mut size: u64 = 0;
        loop {
            if cancel.is_cancelled() {
                drop(out);
                let _ = fs::remove_file(&part);
                return Err(ExtractError::Cancelled);
            }
            let n = entry
                .read(&mut buf)
                .map_err(|e| ExtractError::Failed(format!("解压 {rel_path} 失败：{e}")))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])
                .map_err(|e| ExtractError::Failed(format!("写入 {rel_path} 失败：{e}")))?;
            hasher.update(&buf[..n]);
            size += n as u64;
        }
        out.flush()
            .map_err(|e| ExtractError::Failed(format!("刷新 {rel_path} 失败：{e}")))?;
        drop(out);
        fs::rename(&part, &dest)
            .map_err(|e| ExtractError::Failed(format!("落盘 {rel_path} 失败：{e}")))?;
        let group = infer_archive_group(&rel_path, kind, &fallback);
        stored.push(StoredLocalFile {
            rel_path,
            size,
            md5: hex::encode(hasher.finalize()),
            group,
        });
    }

    if stored.is_empty() {
        return Err(ExtractError::Failed(
            "压缩包内没有符合过滤条件的文件".to_string(),
        ));
    }
    if !plan.keep_archive {
        let _ = fs::remove_file(&archive_path);
    }
    Ok(stored)
}

async fn extract_archive(
    jf: &JobFile,
    plan: &ArchivePlan,
    kind: AssetKind,
    staging: &Path,
    cancel: &CancellationToken,
) -> Result<Vec<StoredLocalFile>, ExtractError> {
    let jf = jf.clone();
    let plan = plan.clone();
    let staging = staging.to_path_buf();
    let cancel = cancel.clone();
    match tokio::task::spawn_blocking(move || {
        extract_archive_blocking(&jf, &plan, kind, &staging, &cancel)
    })
    .await
    {
        Ok(result) => result,
        Err(e) => Err(ExtractError::Failed(format!("解压任务异常：{e}"))),
    }
}

async fn fetch_cover(
    client: &reqwest::Client,
    job: &DownloadJob,
    staging: &Path,
    auth_headers: &[(String, String)],
) -> Option<String> {
    let url = job.spec.asset.thumbnail_url.trim();
    if url.is_empty() {
        return None;
    }
    let mut request = client.get(url).timeout(Duration::from_secs(25));
    for (name, value) in auth_headers {
        request = request.header(name.as_str(), value.as_str());
    }
    let resp = request.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
        return None;
    }
    let file_name = if content_type.contains("png") {
        "cover.png"
    } else if content_type.contains("jpeg") || content_type.contains("jpg") {
        "cover.jpg"
    } else {
        "cover.webp"
    };
    tokio::fs::write(staging.join(file_name), &bytes).await.ok()?;
    Some(file_name.to_string())
}

async fn write_bundle_metadata(
    job: &DownloadJob,
    files: &[StoredLocalFile],
    cover_file: Option<&str>,
    staging: &Path,
) -> Result<()> {
    let bundle = serde_json::json!({
        "schema_version": 1,
        "generator": "PolyForge",
        "version": env!("CARGO_PKG_VERSION"),
        "written_at": unix_now(),
        "job_id": job.id,
        "provider": job.spec.asset.provider,
        "asset": job.spec.asset,
        "resolution": job.spec.resolution,
        "format": job.spec.format,
        "groups": job.spec.groups,
        "dest_rel": job.spec.dest_rel,
        "local_id": job.spec.local_id,
        "cover_file": cover_file,
        "files": files,
    });
    let raw = serde_json::to_string_pretty(&bundle)?;
    tokio::fs::write(staging.join("polyforge.asset.json"), raw).await?;
    Ok(())
}

async fn commit_staging(
    mgr: &JobManager,
    job: &DownloadJob,
    files: &[StoredLocalFile],
    cover_file: Option<String>,
    staging: &Path,
) -> Result<(), String> {
    let final_dir = mgr.paths.library_root().join(&job.spec.dest_rel);
    if let Some(parent) = final_dir.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("无法创建资产目录：{e}"))?;
    }

    let backup = mgr.paths.staging_dir().join(format!("{}_old", job.id));
    let had_backup = if tokio::fs::try_exists(&final_dir).await.unwrap_or(false) {
        let _ = tokio::fs::remove_dir_all(&backup).await;
        tokio::fs::rename(&final_dir, &backup)
            .await
            .map_err(|e| format!("备份旧版本失败：{e}"))?;
        true
    } else {
        false
    };

    if let Err(e) = tokio::fs::rename(staging, &final_dir).await {
        if had_backup {
            let _ = tokio::fs::rename(&backup, &final_dir).await;
        }
        return Err(format!("提交资产目录失败：{e}"));
    }

    let now = unix_now();
    let size_bytes: u64 = files.iter().map(|f| f.size).sum();
    let record = LocalAssetRecord {
        id: job.spec.local_id.clone(),
        provider: job.spec.asset.provider.clone(),
        asset_id: job.spec.asset.id.clone(),
        title: job.spec.asset.name.clone(),
        kind: job.spec.asset.kind,
        resolution: job.spec.resolution.clone(),
        format: job.spec.format.clone(),
        dest_rel: job.spec.dest_rel.clone(),
        size_bytes,
        file_count: files.len(),
        cover_file,
        meta: job.spec.asset.clone(),
        files: files.to_vec(),
        groups: job.spec.groups.clone(),
        downloaded_at: now,
        updated_at: now,
    };

    if let Err(e) = mgr.db.upsert_library_asset(&record) {
        let _ = tokio::fs::remove_dir_all(&final_dir).await;
        if had_backup {
            let _ = tokio::fs::rename(&backup, &final_dir).await;
        }
        return Err(format!("写入本地资产库索引失败：{e:#}"));
    }

    if had_backup {
        let _ = tokio::fs::remove_dir_all(&backup).await;
    }
    Ok(())
}

async fn run_job_lifecycle(
    mgr: &JobManager,
    job: &DownloadJob,
    rt: &JobRuntime,
    staging: &Path,
) -> Result<(), JobFailure> {
    let job_id = job.id.as_str();
    if let Err(e) = mgr.db.mark_job_running(job_id, unix_now()) {
        return Err(JobFailure::Failed(format!("更新任务状态失败：{e:#}")));
    }
    *rt.started_at.lock().unwrap() = Some(Instant::now());
    if rt.cancel.is_cancelled() {
        return Err(JobFailure::Cancelled);
    }
    tokio::fs::create_dir_all(staging)
        .await
        .map_err(|e| JobFailure::Failed(format!("创建暂存目录失败：{e}")))?;

    let mut stored: Vec<StoredLocalFile> = Vec::with_capacity(job.files.len());
    for jf in &job.files {
        if rt.cancel.is_cancelled() {
            return Err(JobFailure::Cancelled);
        }
        rt.set_current(Some(jf.rel_path.clone()));
        let _ = mgr
            .db
            .update_job_file_status(job_id, &jf.rel_path, "downloading", None);

        let auth_headers = mgr.auth_headers(jf.auth.as_deref());
        match download_one_file(&mgr.download_client, jf, staging, rt, &auth_headers).await {
            Ok(downloaded) => {
                let mut extracted: Option<Vec<StoredLocalFile>> = None;
                if let Some(plan) = &jf.archive {
                    rt.set_current(Some(format!("{} · 正在解压", jf.rel_path)));
                    match extract_archive(jf, plan, job.spec.asset.kind, staging, &rt.cancel).await {
                        Ok(list) => extracted = Some(list),
                        Err(ExtractError::Cancelled) => return Err(JobFailure::Cancelled),
                        Err(ExtractError::Failed(message)) => {
                            let _ = mgr.db.update_job_file_status(
                                job_id,
                                &jf.rel_path,
                                "failed",
                                Some(&message),
                            );
                            rt.set_current(None);
                            return Err(JobFailure::Failed(format!("{}：解压失败：{}", jf.rel_path, message)));
                        }
                    }
                }
                let _ = mgr
                    .db
                    .update_job_file_status(job_id, &jf.rel_path, "done", None);
                rt.set_current(None);
                // Keep progress monotonic: move active bytes into the completed bucket.
                rt.completed_bytes
                    .fetch_add(downloaded.size, Ordering::SeqCst);
                rt.active_file_bytes.store(0, Ordering::SeqCst);
                rt.completed_files.fetch_add(1, Ordering::SeqCst);
                match extracted {
                    Some(list) => stored.extend(list),
                    None => stored.push(StoredLocalFile {
                        rel_path: jf.rel_path.clone(),
                        size: downloaded.size,
                        md5: downloaded.md5,
                        group: jf.group.clone(),
                    }),
                }
            }
            Err(FileError::Cancelled) => return Err(JobFailure::Cancelled),
            Err(FileError::Failed(message)) => {
                let _ = mgr.db.update_job_file_status(
                    job_id,
                    &jf.rel_path,
                    "failed",
                    Some(&message),
                );
                rt.set_current(None);
                return Err(JobFailure::Failed(format!("{}：{}", jf.rel_path, message)));
            }
        }
    }

    if rt.cancel.is_cancelled() {
        return Err(JobFailure::Cancelled);
    }
    rt.set_current(None);
    let _ = mgr.db.update_job_status(job_id, "verifying", None);

    let cover_auth = if job.spec.asset.provider == "polypizza" {
        vec![("polypizza".to_string(), String::new())]
    } else {
        Vec::new()
    };
    let cover_headers: Vec<(String, String)> = cover_auth
        .iter()
        .flat_map(|(kind, _)| mgr.auth_headers(Some(kind.as_str())))
        .collect();
    let cover_file = fetch_cover(&mgr.http, job, staging, &cover_headers).await;
    write_bundle_metadata(job, &stored, cover_file.as_deref(), staging)
        .await
        .map_err(|e| JobFailure::Failed(format!("写入资产元数据失败：{e:#}")))?;
    commit_staging(mgr, job, &stored, cover_file, staging)
        .await
        .map_err(JobFailure::Failed)?;
    Ok(())
}

async fn run_job(mgr: Arc<JobManager>, job: DownloadJob, rt: Arc<JobRuntime>) {
    let job_id = job.id.clone();

    let permit = match mgr.gate.acquire(&rt.cancel).await {
        Some(permit) => permit,
        None => {
            let _ = mgr.db.finish_job(
                &job_id,
                "cancelled",
                None,
                job.total_bytes,
                0,
                job.total_files,
                0,
                unix_now(),
            );
            mgr.runtimes.write().unwrap().remove(&job_id);
            return;
        }
    };

    if rt.cancel.is_cancelled() {
        let _ = mgr.db.finish_job(
            &job_id,
            "cancelled",
            None,
            job.total_bytes,
            0,
            job.total_files,
            0,
            unix_now(),
        );
        mgr.runtimes.write().unwrap().remove(&job_id);
        drop(permit);
        return;
    }

    let staging = mgr.paths.staging_dir().join(&job_id);
    let outcome = run_job_lifecycle(&mgr, &job, &rt, &staging).await;
    match outcome {
        Ok(()) => {
            if let Err(e) = mgr.db.finish_job(
                &job_id,
                "completed",
                None,
                job.total_bytes,
                job.total_bytes,
                job.total_files,
                job.total_files,
                unix_now(),
            ) {
                tracing::error!("更新任务完成状态失败（{job_id}）：{e:#}");
            }
        }
        Err(JobFailure::Cancelled) => {
            let _ = tokio::fs::remove_dir_all(&staging).await;
            let downloaded = rt.downloaded().min(job.total_bytes);
            let _ = mgr.db.finish_job(
                &job_id,
                "cancelled",
                None,
                job.total_bytes,
                downloaded,
                job.total_files,
                rt.completed_files(),
                unix_now(),
            );
        }
        Err(JobFailure::Failed(message)) => {
            let _ = tokio::fs::remove_dir_all(&staging).await;
            let downloaded = rt.downloaded().min(job.total_bytes);
            let _ = mgr.db.finish_job(
                &job_id,
                "failed",
                Some(&message),
                job.total_bytes,
                downloaded,
                job.total_files,
                rt.completed_files(),
                unix_now(),
            );
            tracing::warn!("下载任务 {job_id} 失败：{message}");
        }
    }

    mgr.runtimes.write().unwrap().remove(&job_id);
    drop(permit);
}