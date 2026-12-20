//! Data migration: relocate the local asset library to a new directory, and
//! export / import a portable ZIP package containing assets, SQLite index and
//! optional local configuration.

use crate::config::{resolve_library_root, save_config, unix_now, AppConfig, Paths};
use crate::db::Db;
use crate::models::LocalAssetRecord;
use crate::providers::sanitize_relative_path;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const MIGRATION_FORMAT: &str = "polyforge-migration";
pub const MIGRATION_SCHEMA_VERSION: u32 = 1;

const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
const MAX_INDEX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 300_000;
/// Extra uncompressed bytes allowed beyond the indexed asset size (covers,
/// `polyforge.asset.json`, filesystem padding).
const EXTRACT_SLACK_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationManifest {
    pub format: String,
    pub schema_version: u32,
    pub app_version: String,
    pub exported_at: i64,
    pub source_home: String,
    pub source_library_root: String,
    pub asset_count: usize,
    pub file_count: usize,
    pub total_bytes: u64,
    pub includes_credentials: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct MigrationIndex {
    schema_version: u32,
    records: Vec<LocalAssetRecord>,
}

#[derive(Debug, Clone)]
pub struct ExportOutcome {
    pub filename: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub manifest: MigrationManifest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictPolicy {
    Skip,
    Overwrite,
}

impl ConflictPolicy {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "overwrite" | "replace" => ConflictPolicy::Overwrite,
            _ => ConflictPolicy::Skip,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportFailure {
    pub id: String,
    pub title: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportResult {
    pub imported: usize,
    pub skipped: usize,
    pub failed: usize,
    pub imported_files: usize,
    pub imported_bytes: u64,
    pub total_assets: usize,
    pub package_version: String,
    pub exported_at: i64,
    pub package_includes_credentials: bool,
    pub applied_credentials: bool,
    pub failures: Vec<ImportFailure>,
}

/// Credentials carried by a migration package. Never serialized to API output.
#[derive(Debug, Clone, Default)]
pub struct ImportedCredentials {
    pub poly_pizza_api_key: Option<String>,
    pub sketchfab_api_token: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ImportOutcome {
    pub result: ImportResult,
    pub credentials: Option<ImportedCredentials>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RelocateResult {
    pub from: String,
    pub to: String,
    pub moved_assets: usize,
    pub moved_files: usize,
    pub moved_bytes: u64,
    pub removed_old: bool,
    pub warning: Option<String>,
    pub config_library_dir: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RelocateOutcome {
    pub config: AppConfig,
    pub result: RelocateResult,
}

// ---------------------------------------------------------------------------
// Path helpers
// ---------------------------------------------------------------------------

fn normalize_slashes(value: &str) -> String {
    value.replace('\\', "/")
}

/// Validate a path that will live inside the managed library root. Unlike the
/// general sanitizer this also rejects hidden components such as `.staging`.
fn validate_rel_path(input: &str) -> Result<String> {
    let safe = sanitize_relative_path(input)?;
    if safe.split('/').any(|part| part.starts_with('.')) {
        bail!("路径不允许包含隐藏目录或隐藏文件：{input}");
    }
    Ok(safe)
}

/// Make an absolute, lexically normalized path anchored at `home`.
fn absolutize(home: &Path, input: &str) -> Result<PathBuf> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("路径不能为空");
    }
    let raw = PathBuf::from(trimmed);
    let joined = if raw.is_absolute() {
        raw
    } else {
        home.join(raw)
    };
    let mut out = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    bail!("路径超出文件系统根目录：{input}");
                }
            }
            Component::Normal(part) => out.push(part),
        }
    }
    if out.parent().is_none() {
        bail!("不能直接使用磁盘根目录：{input}");
    }
    Ok(out)
}

fn path_key(path: &Path) -> String {
    let text = normalize_slashes(&path.to_string_lossy());
    let trimmed = text.trim_end_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    if lower.is_empty() {
        "/".to_string()
    } else {
        lower
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

/// True when `child` is equal to or nested inside `parent`.
fn is_same_or_inside(child: &Path, parent: &Path) -> bool {
    let c = path_key(child);
    let p = path_key(parent);
    if c == p {
        return true;
    }
    let prefix = if p.ends_with('/') {
        p
    } else {
        format!("{p}/")
    };
    c.starts_with(&prefix)
}

fn clear_directory_contents(dir: &Path) {
    if let Ok(entries) = fs::read_dir(dir) {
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

fn cleanup_failed_target(target: &Path, existed_before: bool) {
    if existed_before {
        clear_directory_contents(target);
    } else {
        let _ = fs::remove_dir_all(target);
    }
}

// ---------------------------------------------------------------------------
// Library relocation
// ---------------------------------------------------------------------------

fn verify_records_on_root(root: &Path, records: &[LocalAssetRecord]) -> Result<()> {
    for record in records {
        let dest = validate_rel_path(&record.dest_rel)?;
        let dir = root.join(&dest);
        if !dir.is_dir() {
            bail!("目标目录缺少资产目录：{}（{}）", record.title, dest);
        }
        for file in &record.files {
            let rel = validate_rel_path(&file.rel_path)?;
            let path = dir.join(&rel);
            let meta = fs::metadata(&path)
                .with_context(|| format!("目标目录缺少文件：{} / {}", record.title, file.rel_path))?;
            if !meta.is_file() {
                bail!("目标文件类型异常：{} / {}", record.title, file.rel_path);
            }
            if meta.len() != file.size {
                bail!(
                    "目标文件大小不一致：{} / {}（期望 {} 字节，实际 {} 字节）",
                    record.title,
                    file.rel_path,
                    file.size,
                    meta.len()
                );
            }
        }
    }
    Ok(())
}

/// Recursively copy regular files from `src` to `dst`, skipping the top-level
/// `.staging` work directory. Returns (files copied, bytes copied).
fn copy_dir_contents(src: &Path, dst: &Path, is_root: bool) -> Result<(usize, u64)> {
    fs::create_dir_all(dst).with_context(|| format!("无法创建目录 {}", dst.display()))?;
    let mut files = 0usize;
    let mut bytes = 0u64;
    for entry in fs::read_dir(src).with_context(|| format!("无法读取目录 {}", src.display()))? {
        let entry = entry?;
        let name = entry.file_name();
        if is_root && name == ".staging" {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            let (sub_files, sub_bytes) = copy_dir_contents(&from, &to, false)?;
            files += sub_files;
            bytes += sub_bytes;
        } else if file_type.is_file() {
            let copied = fs::copy(&from, &to)
                .with_context(|| format!("复制文件失败：{} → {}", from.display(), to.display()))?;
            files += 1;
            bytes += copied;
        }
    }
    Ok((files, bytes))
}

/// Move all indexed library assets to `target_input`, verify the copy, persist
/// the new `library_dir`, switch the live root and remove the old directory.
pub fn relocate_library(
    paths: &Paths,
    db: &Db,
    config: &AppConfig,
    target_input: &str,
) -> Result<RelocateOutcome> {
    let from = paths.library_root();
    let from_abs = absolutize(&paths.home, &from.to_string_lossy())?;
    let to = absolutize(&paths.home, target_input)?;

    if same_path(&from_abs, &to) {
        bail!("目标目录与当前资产库相同，无需迁移");
    }
    if is_same_or_inside(&to, &from_abs) {
        bail!("目标目录不能位于当前资产库内部，请选择独立目录");
    }
    if is_same_or_inside(&from_abs, &to) {
        bail!("目标目录不能包含当前资产库，请选择独立的子目录");
    }
    let home_abs = absolutize(&paths.home, &paths.home.to_string_lossy())?;
    let data_abs = absolutize(&paths.home, &paths.data_dir.to_string_lossy())?;
    if same_path(&to, &home_abs) || same_path(&to, &data_abs) {
        bail!("目标目录不能是主目录或数据目录，请选择专门存放资产的目录");
    }
    if is_same_or_inside(&data_abs, &to) || is_same_or_inside(&to, &data_abs) {
        bail!("目标目录不能与数据目录互相包含，请选择独立目录");
    }
    if db.count_active_jobs()? > 0 {
        bail!("有正在进行的下载任务，请等待完成或取消后再迁移资产库");
    }
    if to.exists() {
        if !to.is_dir() {
            bail!("目标路径已存在且不是文件夹：{}", to.display());
        }
        let mut entries = fs::read_dir(&to)
            .with_context(|| format!("无法读取目标目录 {}", to.display()))?;
        if entries.next().is_some() {
            bail!("目标目录非空，请选择空目录或不存在的目录：{}", to.display());
        }
    }

    let records = db.list_library_records()?;
    // Validate the source library before copying anything.
    for record in &records {
        let dest = validate_rel_path(&record.dest_rel)?;
        let dir = from.join(&dest);
        if !dir.is_dir() {
            bail!(
                "当前资产库缺少资产目录：{}（{}），请先运行完整性校验并清理异常资产",
                record.title,
                dest
            );
        }
        for file in &record.files {
            let rel = validate_rel_path(&file.rel_path)?;
            let path = dir.join(&rel);
            let meta = fs::metadata(&path)
                .with_context(|| format!("当前资产库缺少文件：{} / {}", record.title, file.rel_path))?;
            if !meta.is_file() || meta.len() != file.size {
                bail!(
                    "当前资产文件异常：{} / {}（请先校验或修复后再迁移）",
                    record.title,
                    file.rel_path
                );
            }
        }
    }

    let existed_before = to.exists();
    fs::create_dir_all(&to).with_context(|| format!("无法创建目标目录 {}", to.display()))?;

    let copy_result: Result<(usize, u64)> = (|| {
        let (files, bytes) = copy_dir_contents(&from, &to, true)?;
        verify_records_on_root(&to, &records)?;
        Ok((files, bytes))
    })();
    let (moved_files, moved_bytes) = match copy_result {
        Ok(counts) => counts,
        Err(err) => {
            cleanup_failed_target(&to, existed_before);
            return Err(err);
        }
    };

    let default_root = resolve_library_root(&paths.home, None);
    let mut new_config = config.clone();
    new_config.library_dir = if same_path(&to, &default_root) {
        None
    } else {
        Some(to.display().to_string())
    };
    if let Err(err) = save_config(&paths.config_path, &new_config) {
        cleanup_failed_target(&to, existed_before);
        return Err(err);
    }

    paths.set_library_root(to.clone());
    if let Err(err) = paths.ensure_runtime_dirs() {
        cleanup_failed_target(&to, existed_before);
        paths.set_library_root(from.clone());
        let _ = save_config(&paths.config_path, config);
        return Err(err);
    }

    // Only clean up the old directory when it cannot possibly contain the
    // home/data directory itself (guards against legacy custom library_dir
    // values such as the project root).
    let old_contains_runtime = is_same_or_inside(&paths.home, &from_abs)
        || is_same_or_inside(&paths.data_dir, &from_abs)
        || same_path(&from_abs, &home_abs)
        || same_path(&from_abs, &data_abs);
    let (removed_old, warning) = if old_contains_runtime {
        (
            false,
            Some(format!(
                "旧资产库目录与主目录存在包含关系，未自动清理：{}",
                from.display()
            )),
        )
    } else {
        match fs::remove_dir_all(&from) {
            Ok(()) => (true, None),
            Err(err) => (
                false,
                Some(format!(
                    "旧资产库目录未能自动清理：{}（{}）。确认新目录正常后可手动删除。",
                    from.display(),
                    err
                )),
            ),
        }
    };

    Ok(RelocateOutcome {
        config: new_config.clone(),
        result: RelocateResult {
            from: from.display().to_string(),
            to: to.display().to_string(),
            moved_assets: records.len(),
            moved_files,
            moved_bytes,
            removed_old,
            warning,
            config_library_dir: new_config.library_dir.clone(),
        },
    })
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

fn should_deflate(rel_path: &str) -> bool {
    let ext = Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    !matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "glb" | "zip" | "exr" | "hdr" | "ktx2" | "basis" | "usdz"
    )
}

fn collect_files_for_zip(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf, u64)>,
) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("无法读取目录 {}", dir.display()))? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let path = entry.path();
        if file_type.is_dir() {
            collect_files_for_zip(root, &path, out)?;
        } else if file_type.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|_| anyhow!("无法计算相对路径：{}", path.display()))?;
            let rel = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join("/");
            let rel = validate_rel_path(&rel)?;
            let size = entry.metadata()?.len();
            out.push((rel, path, size));
        }
    }
    Ok(())
}

fn write_zip_bytes<W: Write + io::Seek>(
    writer: &mut ZipWriter<W>,
    name: &str,
    bytes: &[u8],
) -> Result<()> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);
    writer
        .start_file(name, options)
        .with_context(|| format!("写入迁移包条目失败：{name}"))?;
    writer.write_all(bytes)?;
    Ok(())
}

/// Build a portable ZIP package in `data/exports/` containing all library
/// files, the SQLite index records and the local configuration.
pub fn export_migration_package(
    paths: &Paths,
    db: &Db,
    config: &AppConfig,
    include_credentials: bool,
) -> Result<ExportOutcome> {
    let mut records = db.list_library_records()?;
    let library_root = paths.library_root();

    struct Bundle {
        record: LocalAssetRecord,
        files: Vec<(String, PathBuf, u64)>,
    }

    let mut bundles: Vec<Bundle> = Vec::with_capacity(records.len());
    let mut total_files = 0usize;
    let mut total_bytes = 0u64;

    for mut record in records.drain(..) {
        record.dest_rel = validate_rel_path(&record.dest_rel)
            .with_context(|| format!("资产目录记录异常：{}", record.title))?;
        let dir = library_root.join(&record.dest_rel);
        if !dir.is_dir() {
            bail!(
                "本地资产目录不存在：{}（{}）。请先运行完整性校验并清理异常资产后再导出。",
                record.title,
                record.dest_rel
            );
        }
        for file in &record.files {
            let rel = validate_rel_path(&file.rel_path)?;
            let path = dir.join(&rel);
            let meta = fs::metadata(&path)
                .with_context(|| format!("本地资产缺少文件：{} / {}", record.title, file.rel_path))?;
            if !meta.is_file() || meta.len() != file.size {
                bail!(
                    "本地资产文件异常：{} / {}。请先运行完整性校验并修复后再导出。",
                    record.title,
                    file.rel_path
                );
            }
        }
        let mut files = Vec::new();
        collect_files_for_zip(&dir, &dir, &mut files)?;
        files.sort_by(|a, b| a.0.cmp(&b.0));
        total_files += record.files.len();
        total_bytes += record.files.iter().map(|f| f.size).sum::<u64>();
        bundles.push(Bundle { record, files });
    }

    paths.ensure_runtime_dirs()?;
    let tmp_dir = paths.migration_tmp_dir();
    fs::create_dir_all(&tmp_dir)?;
    let tmp_path = tmp_dir.join(format!("export-{}.zip.tmp", uuid::Uuid::new_v4().simple()));

    let manifest = MigrationManifest {
        format: MIGRATION_FORMAT.to_string(),
        schema_version: MIGRATION_SCHEMA_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        exported_at: unix_now(),
        source_home: paths.home.display().to_string(),
        source_library_root: library_root.display().to_string(),
        asset_count: bundles.len(),
        file_count: total_files,
        total_bytes,
        includes_credentials: include_credentials,
    };

    let index = MigrationIndex {
        schema_version: MIGRATION_SCHEMA_VERSION,
        records: bundles.iter().map(|b| b.record.clone()).collect(),
    };

    let mut exported_config = config.clone();
    if !include_credentials {
        exported_config.poly_pizza_api_key = None;
        exported_config.sketchfab_api_token = None;
    }

    let build_result: Result<()> = (|| {
        let file = File::create(&tmp_path)
            .with_context(|| format!("无法创建临时迁移包 {}", tmp_path.display()))?;
        let mut writer = ZipWriter::new(file);
        write_zip_bytes(
            &mut writer,
            "manifest.json",
            &serde_json::to_vec_pretty(&manifest)?,
        )?;
        write_zip_bytes(
            &mut writer,
            "library-index.json",
            &serde_json::to_vec(&index)?,
        )?;
        write_zip_bytes(
            &mut writer,
            "config.json",
            &serde_json::to_vec_pretty(&exported_config)?,
        )?;

        for bundle in &bundles {
            for (rel, source, _size) in &bundle.files {
                let entry_name = format!("library/{}/{}", bundle.record.dest_rel, rel);
                let options = SimpleFileOptions::default()
                    .compression_method(if should_deflate(rel) {
                        CompressionMethod::Deflated
                    } else {
                        CompressionMethod::Stored
                    })
                    .unix_permissions(0o644);
                writer
                    .start_file(entry_name.clone(), options)
                    .with_context(|| format!("写入迁移包条目失败：{entry_name}"))?;
                let mut src = File::open(source)
                    .with_context(|| format!("读取资产文件失败：{}", source.display()))?;
                io::copy(&mut src, &mut writer)
                    .with_context(|| format!("写入迁移包文件失败：{}", source.display()))?;
            }
        }
        let file = writer.finish().context("完成迁移包写入失败")?;
        let _ = file.sync_all();
        Ok(())
    })();

    if let Err(err) = build_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    let exports_dir = paths.exports_dir();
    fs::create_dir_all(&exports_dir)?;
    let filename = format!("polyforge-migration-{}.zip", unix_now());
    let final_path = exports_dir.join(&filename);
    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&tmp_path, &final_path).or_else(|_| -> io::Result<()> {
        fs::copy(&tmp_path, &final_path)?;
        fs::remove_file(&tmp_path)?;
        Ok(())
    })?;

    // Keep only the latest generated package to avoid accumulating copies.
    if let Ok(entries) = fs::read_dir(&exports_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path == final_path {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("polyforge-migration-") && name.ends_with(".zip") {
                let _ = fs::remove_file(path);
            }
        }
    }

    let bytes = fs::metadata(&final_path)?.len();
    Ok(ExportOutcome {
        filename,
        path: final_path,
        bytes,
        manifest,
    })
}

// ---------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------

fn read_zip_json<T: for<'de> Deserialize<'de>>(
    archive: &mut ZipArchive<File>,
    name: &str,
    max_bytes: u64,
) -> Result<T> {
    let mut entry = archive
        .by_name(name)
        .map_err(|_| anyhow!("迁移包缺少 {name}，可能不是有效的 PolyForge 迁移包"))?;
    if entry.size() > max_bytes {
        bail!("迁移包中的 {name} 过大，拒绝读取");
    }
    let mut raw = String::new();
    entry
        .read_to_string(&mut raw)
        .with_context(|| format!("读取迁移包中的 {name} 失败"))?;
    serde_json::from_str(&raw).with_context(|| format!("解析迁移包中的 {name} 失败"))
}

fn is_metadata_entry(name: &str) -> bool {
    matches!(name, "manifest.json" | "library-index.json" | "config.json")
}

fn find_record_for_library_path<'a>(
    records: &'a [LocalAssetRecord],
    record_map: &HashMap<String, usize>,
    rel: &str,
) -> Option<&'a LocalAssetRecord> {
    let parts: Vec<&str> = rel.split('/').collect();
    for depth in (1..parts.len()).rev() {
        let prefix = parts[..depth].join("/");
        if let Some(&idx) = record_map.get(&prefix) {
            return records.get(idx);
        }
    }
    None
}

/// Import a migration package uploaded to `zip_path` into the current library.
/// Assets are extracted into the staging directory and verified before being
/// atomically moved into place. Existing assets follow `conflict`.
pub fn import_migration_package(
    paths: &Paths,
    db: &Db,
    zip_path: &Path,
    conflict: ConflictPolicy,
    apply_credentials: bool,
) -> Result<ImportOutcome> {
    let file = File::open(zip_path)
        .with_context(|| format!("无法打开迁移包 {}", zip_path.display()))?;
    let mut archive =
        ZipArchive::new(file).map_err(|err| anyhow!("无法读取迁移包（请确认是有效的 ZIP 文件）：{err}"))?;

    if archive.len() > MAX_ARCHIVE_ENTRIES {
        bail!("迁移包条目数量异常（{}），拒绝导入", archive.len());
    }

    let manifest: MigrationManifest = read_zip_json(&mut archive, "manifest.json", MAX_MANIFEST_BYTES)?;
    if manifest.format != MIGRATION_FORMAT {
        bail!("不是 PolyForge 迁移包（format 不匹配）");
    }
    if manifest.schema_version != MIGRATION_SCHEMA_VERSION {
        bail!(
            "不支持的迁移包版本 {}（当前仅支持版本 {}）",
            manifest.schema_version,
            MIGRATION_SCHEMA_VERSION
        );
    }

    let index: MigrationIndex = read_zip_json(&mut archive, "library-index.json", MAX_INDEX_BYTES)?;
    if index.schema_version != MIGRATION_SCHEMA_VERSION {
        bail!("迁移包索引版本不受支持：{}", index.schema_version);
    }

    let package_config: Option<AppConfig> = if manifest.includes_credentials {
        let mut entry = archive.by_name("config.json").ok();
        entry.take().and_then(|mut entry| {
            if entry.size() > MAX_CONFIG_BYTES {
                return None;
            }
            let mut raw = String::new();
            entry.read_to_string(&mut raw).ok()?;
            serde_json::from_str(&raw).ok()
        })
    } else {
        None
    };

    // Validate index records and build an id/path lookup.
    let mut records = index.records;
    let mut seen_ids = HashSet::new();
    let mut record_map: HashMap<String, usize> = HashMap::new();
    for (idx, record) in records.iter_mut().enumerate() {
        if record.id.trim().is_empty() {
            bail!("迁移包索引包含空的资产 ID");
        }
        if !seen_ids.insert(record.id.clone()) {
            bail!("迁移包索引包含重复资产：{}", record.id);
        }
        record.dest_rel = validate_rel_path(&record.dest_rel)
            .with_context(|| format!("迁移包中资产 {} 的目录非法", record.id))?;
        for file in &record.files {
            validate_rel_path(&file.rel_path)
                .with_context(|| format!("迁移包中资产 {} 包含非法文件路径", record.id))?;
        }
        if let Some(cover) = record.cover_file.as_deref().filter(|c| !c.is_empty()) {
            validate_rel_path(cover)
                .with_context(|| format!("迁移包中资产 {} 的封面路径非法", record.id))?;
        }
        record_map.insert(record.dest_rel.clone(), idx);
    }

    let staging = paths
        .staging_dir()
        .join(format!("import-{}", uuid::Uuid::new_v4().simple()));
    let outcome: Result<ImportOutcome> = (|| {
        fs::create_dir_all(&staging)
            .with_context(|| format!("无法创建导入暂存目录 {}", staging.display()))?;

        let extract_limit = manifest
            .total_bytes
            .saturating_add(EXTRACT_SLACK_BYTES)
            .max(EXTRACT_SLACK_BYTES);
        let mut extracted_bytes = 0u64;
        let mut extracted_files = 0usize;

        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|err| anyhow!("读取迁移包条目失败：{err}"))?;
            let raw_name = entry.name().to_string();
            if entry.is_dir() || raw_name.ends_with('/') {
                continue;
            }
            let name = normalize_slashes(&raw_name);
            if is_metadata_entry(&name) {
                continue;
            }
            let Some(rest) = name.strip_prefix("library/") else {
                bail!("迁移包包含未知条目：{raw_name}");
            };
            let rel = validate_rel_path(rest)
                .with_context(|| format!("迁移包条目路径非法：{raw_name}"))?;
            if find_record_for_library_path(&records, &record_map, &rel).is_none() {
                bail!("迁移包包含未在索引中声明的文件：{raw_name}");
            }
            let target = staging.join(&rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("无法创建导入目录 {}", parent.display()))?;
            }
            let mut out = File::create(&target)
                .with_context(|| format!("无法写入导入文件 {}", target.display()))?;
            let copied = io::copy(&mut entry, &mut out)
                .with_context(|| format!("解压导入文件失败：{raw_name}"))?;
            extracted_bytes = extracted_bytes.saturating_add(copied);
            if extracted_bytes > extract_limit {
                bail!("迁移包解压后体积超出声明大小，已中止导入");
            }
            extracted_files += 1;
        }

        let library_root = paths.library_root();
        paths.ensure_runtime_dirs()?;

        let mut imported = 0usize;
        let mut skipped = 0usize;
        let mut imported_files = 0usize;
        let mut imported_bytes = 0u64;
        let mut failures: Vec<ImportFailure> = Vec::new();

        for record in &records {
            let staged_dir = staging.join(&record.dest_rel);
            let mut verify_error: Option<String> = None;
            for file in &record.files {
                let path = staged_dir.join(&file.rel_path);
                match fs::metadata(&path) {
                    Ok(meta) if meta.is_file() && meta.len() == file.size => {}
                    Ok(meta) if meta.is_file() => {
                        verify_error = Some(format!(
                            "文件大小不一致：{}（期望 {}，实际 {}）",
                            file.rel_path,
                            file.size,
                            meta.len()
                        ));
                        break;
                    }
                    _ => {
                        verify_error = Some(format!("缺少文件：{}", file.rel_path));
                        break;
                    }
                }
            }
            if let Some(error) = verify_error {
                failures.push(ImportFailure {
                    id: record.id.clone(),
                    title: record.title.clone(),
                    error,
                });
                continue;
            }

            let mut imported_record = record.clone();
            imported_record.cover_file = match imported_record.cover_file.clone() {
                Some(name) if !name.is_empty() && staged_dir.join(&name).is_file() => Some(name),
                _ => None,
            };
            imported_record.size_bytes = imported_record.files.iter().map(|f| f.size).sum();
            imported_record.file_count = imported_record.files.len();

            let final_dir = library_root.join(&imported_record.dest_rel);
            let existing_record = db.get_library_record(&imported_record.id)?;
            let target_exists = final_dir.exists();

            if conflict == ConflictPolicy::Skip && (existing_record.is_some() || target_exists) {
                skipped += 1;
                continue;
            }

            let backup_dir = staging.join(format!("backup-{imported}",));
            let backup_dir = if target_exists && backup_dir.exists() {
                let unique = staging.join(format!("backup-{}-{}", imported, uuid::Uuid::new_v4().simple()));
                unique
            } else {
                backup_dir
            };
            let mut had_backup = false;
            if target_exists {
                if !final_dir.is_dir() {
                    failures.push(ImportFailure {
                        id: imported_record.id.clone(),
                        title: imported_record.title.clone(),
                        error: "目标路径已存在且不是文件夹，无法覆盖".to_string(),
                    });
                    continue;
                }
                if let Err(err) = fs::rename(&final_dir, &backup_dir) {
                    failures.push(ImportFailure {
                        id: imported_record.id.clone(),
                        title: imported_record.title.clone(),
                        error: format!("无法备份已存在的资产目录：{err}"),
                    });
                    continue;
                }
                had_backup = true;
            }

            if let Some(parent) = final_dir.parent() {
                if let Err(err) = fs::create_dir_all(parent) {
                    if had_backup {
                        let _ = fs::rename(&backup_dir, &final_dir);
                    }
                    failures.push(ImportFailure {
                        id: imported_record.id.clone(),
                        title: imported_record.title.clone(),
                        error: format!("无法创建资产目录：{err}"),
                    });
                    continue;
                }
            }
            if let Err(err) = fs::rename(&staged_dir, &final_dir) {
                if had_backup {
                    let _ = fs::rename(&backup_dir, &final_dir);
                }
                failures.push(ImportFailure {
                    id: imported_record.id.clone(),
                    title: imported_record.title.clone(),
                    error: format!("提交资产目录失败：{err}"),
                });
                continue;
            }
            if let Err(err) = db.upsert_library_asset(&imported_record) {
                let _ = fs::remove_dir_all(&final_dir);
                if had_backup {
                    let _ = fs::rename(&backup_dir, &final_dir);
                }
                failures.push(ImportFailure {
                    id: imported_record.id.clone(),
                    title: imported_record.title.clone(),
                    error: format!("写入本地索引失败：{err:#}"),
                });
                continue;
            }
            if had_backup {
                let _ = fs::remove_dir_all(&backup_dir);
            }
            imported += 1;
            imported_files += imported_record.file_count;
            imported_bytes += imported_record.size_bytes;
        }

        let credentials = if apply_credentials && manifest.includes_credentials {
            package_config.as_ref().map(|cfg| ImportedCredentials {
                poly_pizza_api_key: cfg
                    .poly_pizza_api_key
                    .as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(ToOwned::to_owned),
                sketchfab_api_token: cfg
                    .sketchfab_api_token
                    .as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(ToOwned::to_owned),
            })
        } else {
            None
        };
        let applied_credentials = credentials
            .as_ref()
            .map(|c| c.poly_pizza_api_key.is_some() || c.sketchfab_api_token.is_some())
            .unwrap_or(false);

        let result = ImportResult {
            imported,
            skipped,
            failed: failures.len(),
            imported_files,
            imported_bytes,
            total_assets: records.len(),
            package_version: manifest.app_version.clone(),
            exported_at: manifest.exported_at,
            package_includes_credentials: manifest.includes_credentials,
            applied_credentials,
            failures,
        };
        let _ = extracted_files;
        Ok(ImportOutcome {
            result,
            credentials,
        })
    })();

    let _ = fs::remove_dir_all(&staging);
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AssetKind, AssetSummary, StoredLocalFile};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(label: &str) -> Self {
            let seq = TEST_SEQ.fetch_add(1, Ordering::SeqCst);
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(".tmp")
                .join(format!("test-migration-{label}-{}-{seq}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn sample_asset_record(id: &str) -> LocalAssetRecord {
        LocalAssetRecord {
            id: id.to_string(),
            provider: "ambientcg".to_string(),
            asset_id: "Wood066".to_string(),
            title: "Wood 066".to_string(),
            kind: AssetKind::Texture,
            resolution: "1k".to_string(),
            format: "png".to_string(),
            dest_rel: "ambientcg/textures/Wood066/1k_png".to_string(),
            size_bytes: 5 + 3,
            file_count: 2,
            cover_file: Some("cover.png".to_string()),
            meta: AssetSummary {
                id: "Wood066".to_string(),
                provider: "ambientcg".to_string(),
                kind: AssetKind::Texture,
                name: "Wood 066".to_string(),
                ..AssetSummary::default()
            },
            files: vec![
                StoredLocalFile {
                    rel_path: "Wood066_Color.png".to_string(),
                    size: 5,
                    md5: "a".to_string(),
                    group: "diffuse".to_string(),
                },
                StoredLocalFile {
                    rel_path: "Wood066_NormalGL.png".to_string(),
                    size: 3,
                    md5: "b".to_string(),
                    group: "nor_gl".to_string(),
                },
            ],
            groups: vec!["package".to_string()],
            downloaded_at: 100,
            updated_at: 100,
        }
    }

    fn seed_library(root: &Path, record: &LocalAssetRecord) {
        let dir = root.join(&record.dest_rel);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Wood066_Color.png"), b"color").unwrap();
        fs::write(dir.join("Wood066_NormalGL.png"), b"nrm").unwrap();
        fs::write(dir.join("cover.png"), b"cover").unwrap();
        fs::write(dir.join("polyforge.asset.json"), b"{}").unwrap();
    }

    #[test]
    fn validates_migration_paths_and_conflict_policy() {
        assert_eq!(ConflictPolicy::parse("overwrite"), ConflictPolicy::Overwrite);
        assert_eq!(ConflictPolicy::parse("skip"), ConflictPolicy::Skip);
        assert_eq!(ConflictPolicy::parse("anything"), ConflictPolicy::Skip);
        assert!(validate_rel_path("ambientcg/textures/Wood066/1k_png").is_ok());
        assert!(validate_rel_path("../outside").is_err());
        assert!(validate_rel_path(".staging/evil").is_err());
        assert!(validate_rel_path("/abs/path").is_err());
    }

    #[test]
    fn exports_and_imports_library_package() {
        let test = TestDir::new("roundtrip");
        let src_home = test.path.join("source-home");
        let dst_home = test.path.join("target-home");

        let (paths, config) = {
            let paths = Paths::new(src_home.clone(), None).unwrap();
            let config = AppConfig {
                poly_pizza_api_key: Some("secret-poly".to_string()),
                ..AppConfig::default()
            };
            let db = Db::open(&paths.db_path).unwrap();
            let record = sample_asset_record("ambientcg:Wood066:1k:png");
            seed_library(&paths.library_root(), &record);
            db.upsert_library_asset(&record).unwrap();

            let outcome = export_migration_package(&paths, &db, &config, false).unwrap();
            assert_eq!(outcome.manifest.asset_count, 1);
            assert_eq!(outcome.manifest.file_count, 2);
            assert!(!outcome.manifest.includes_credentials);
            assert!(outcome.path.is_file());

            let mut archive = ZipArchive::new(File::open(&outcome.path).unwrap()).unwrap();
            let mut raw = String::new();
            archive.by_name("config.json").unwrap().read_to_string(&mut raw).unwrap();
            assert!(!raw.contains("secret-poly"));

            let dst_paths = Paths::new(dst_home.clone(), None).unwrap();
            let dst_db = Db::open(&dst_paths.db_path).unwrap();
            let imported =
                import_migration_package(&dst_paths, &dst_db, &outcome.path, ConflictPolicy::Skip, true)
                    .unwrap();
            assert_eq!(imported.result.imported, 1);
            assert_eq!(imported.result.skipped, 0);
            assert_eq!(imported.result.failed, 0);
            assert!(imported.credentials.is_none());

            // Second import skips existing assets.
            let again =
                import_migration_package(&dst_paths, &dst_db, &outcome.path, ConflictPolicy::Skip, false)
                    .unwrap();
            assert_eq!(again.result.skipped, 1);
            assert_eq!(again.result.imported, 0);

            // Overwrite policy still imports.
            let overwrite =
                import_migration_package(&dst_paths, &dst_db, &outcome.path, ConflictPolicy::Overwrite, false)
                    .unwrap();
            assert_eq!(overwrite.result.imported, 1);
            let records = dst_db.list_library_records().unwrap();
            assert_eq!(records.len(), 1);
            let dst_dir = dst_paths.library_root().join(&records[0].dest_rel);
            assert!(dst_dir.join("Wood066_Color.png").is_file());
            assert!(dst_dir.join("cover.png").is_file());
            (paths, config)
        };
        drop(paths);
        drop(config);
    }

    #[test]
    fn exports_credentials_only_when_requested() {
        let test = TestDir::new("creds");
        let paths = Paths::new(test.path.join("home"), None).unwrap();
        let db = Db::open(&paths.db_path).unwrap();
        let record = sample_asset_record("ambientcg:Wood066:1k:png");
        seed_library(&paths.library_root(), &record);
        db.upsert_library_asset(&record).unwrap();
        let config = AppConfig {
            poly_pizza_api_key: Some("poly-secret".to_string()),
            sketchfab_api_token: Some("sf-secret".to_string()),
            ..AppConfig::default()
        };

        let outcome = export_migration_package(&paths, &db, &config, true).unwrap();
        assert!(outcome.manifest.includes_credentials);
        let mut archive = ZipArchive::new(File::open(&outcome.path).unwrap()).unwrap();
        let mut raw = String::new();
        archive.by_name("config.json").unwrap().read_to_string(&mut raw).unwrap();
        assert!(raw.contains("poly-secret"));
        assert!(raw.contains("sf-secret"));

        let dst_paths = Paths::new(test.path.join("home2"), None).unwrap();
        let dst_db = Db::open(&dst_paths.db_path).unwrap();
        let imported =
            import_migration_package(&dst_paths, &dst_db, &outcome.path, ConflictPolicy::Overwrite, true)
                .unwrap();
        assert!(imported.result.applied_credentials);
        let creds = imported.credentials.expect("credentials returned");
        assert_eq!(creds.poly_pizza_api_key.as_deref(), Some("poly-secret"));
        assert_eq!(creds.sketchfab_api_token.as_deref(), Some("sf-secret"));

        let ignored =
            import_migration_package(&dst_paths, &dst_db, &outcome.path, ConflictPolicy::Overwrite, false)
                .unwrap();
        assert!(!ignored.result.applied_credentials);
        assert!(ignored.credentials.is_none());
    }

    #[test]
    fn relocates_library_and_switches_config() {
        let test = TestDir::new("relocate");
        let home = test.path.join("home");
        let target = test.path.join("new-library-location");
        let paths = Paths::new(home.clone(), None).unwrap();
        let db = Db::open(&paths.db_path).unwrap();
        let record = sample_asset_record("ambientcg:Wood066:1k:png");
        seed_library(&paths.library_root(), &record);
        db.upsert_library_asset(&record).unwrap();
        let old_root = paths.library_root();
        let config = AppConfig::default();

        let outcome = relocate_library(&paths, &db, &config, &target.to_string_lossy()).unwrap();
        assert_eq!(outcome.result.moved_assets, 1);
        assert!(outcome.result.removed_old);
        assert_eq!(path_key(&paths.library_root()), path_key(&target));
        assert!(!old_root.exists());
        assert!(target.join(&record.dest_rel).join("Wood066_Color.png").is_file());
        assert!(target.join(&record.dest_rel).join("polyforge.asset.json").is_file());
        let saved = fs::read_to_string(&paths.config_path).unwrap();
        assert!(saved.contains("new-library-location"));
        assert_eq!(outcome.config.library_dir.as_deref(), Some(target.to_string_lossy().as_ref()));

        // Non-empty destination must be rejected.
        let non_empty = test.path.join("non-empty");
        fs::create_dir_all(&non_empty).unwrap();
        fs::write(non_empty.join("keep.txt"), b"keep").unwrap();
        assert!(relocate_library(&paths, &db, &outcome.config, &non_empty.to_string_lossy()).is_err());
        assert!(non_empty.join("keep.txt").is_file());
    }
}