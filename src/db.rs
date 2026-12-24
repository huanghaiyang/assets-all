use crate::external_calls::{
    CallerStat, ExternalCallLog, ExternalCallStats, MAX_STORED_CALLS,
};
use crate::models::*;
use anyhow::{anyhow, Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS jobs (
    id TEXT PRIMARY KEY,
    spec_json TEXT NOT NULL,
    status TEXT NOT NULL,
    error TEXT,
    total_bytes INTEGER NOT NULL DEFAULT 0,
    downloaded_bytes INTEGER NOT NULL DEFAULT 0,
    total_files INTEGER NOT NULL DEFAULT 0,
    completed_files INTEGER NOT NULL DEFAULT 0,
    current_file TEXT,
    created_at INTEGER NOT NULL,
    started_at INTEGER,
    finished_at INTEGER
);

CREATE TABLE IF NOT EXISTS job_files (
    job_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    rel_path TEXT NOT NULL,
    url TEXT NOT NULL,
    size INTEGER NOT NULL,
    md5 TEXT NOT NULL DEFAULT '',
    group_name TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'pending',
    error TEXT,
    archive_json TEXT,
    auth_kind TEXT,
    referer TEXT,
    PRIMARY KEY (job_id, rel_path),
    FOREIGN KEY (job_id) REFERENCES jobs(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS library_assets (
    id TEXT PRIMARY KEY,
    provider TEXT NOT NULL,
    asset_id TEXT NOT NULL,
    title TEXT NOT NULL,
    kind TEXT NOT NULL,
    resolution TEXT NOT NULL,
    format TEXT NOT NULL,
    dest_rel TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    file_count INTEGER NOT NULL,
    cover_file TEXT,
    meta_json TEXT NOT NULL,
    files_json TEXT NOT NULL,
    groups_json TEXT NOT NULL,
    downloaded_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS external_calls (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts INTEGER NOT NULL,
    caller TEXT NOT NULL,
    transport TEXT NOT NULL,
    method TEXT NOT NULL,
    path TEXT NOT NULL,
    action TEXT NOT NULL DEFAULT '',
    query TEXT,
    status INTEGER NOT NULL,
    ok INTEGER NOT NULL DEFAULT 1,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    result_count INTEGER,
    user_agent TEXT,
    error TEXT
);
CREATE INDEX IF NOT EXISTS idx_external_calls_caller ON external_calls(caller);
CREATE INDEX IF NOT EXISTS idx_external_calls_ts ON external_calls(ts DESC);
"#;

pub struct Db {
    conn: Mutex<Connection>,
}

struct JobHeader {
    id: String,
    spec_json: String,
    status: String,
    error: Option<String>,
    total_bytes: i64,
    downloaded_bytes: i64,
    total_files: i64,
    completed_files: i64,
    current_file: Option<String>,
    created_at: i64,
    started_at: Option<i64>,
    finished_at: Option<i64>,
}

impl JobHeader {
    fn into_job(self, files: Vec<JobFile>) -> Result<DownloadJob> {
        let spec: JobSpec = serde_json::from_str(&self.spec_json)
            .with_context(|| format!("解析任务配置失败（{}）", self.id))?;
        Ok(DownloadJob {
            id: self.id,
            spec,
            status: self.status,
            error: self.error,
            total_bytes: self.total_bytes.max(0) as u64,
            downloaded_bytes: self.downloaded_bytes.max(0) as u64,
            total_files: self.total_files.max(0) as usize,
            completed_files: self.completed_files.max(0) as usize,
            current_file: self.current_file,
            speed_bps: 0,
            created_at: self.created_at,
            started_at: self.started_at,
            finished_at: self.finished_at,
            files,
        })
    }
}

struct LibraryRow {
    id: String,
    provider: String,
    asset_id: String,
    title: String,
    kind: String,
    resolution: String,
    format: String,
    dest_rel: String,
    size_bytes: i64,
    file_count: i64,
    cover_file: Option<String>,
    meta_json: String,
    files_json: String,
    groups_json: String,
    downloaded_at: i64,
    updated_at: i64,
}

impl LibraryRow {
    fn into_record(self) -> Result<LocalAssetRecord> {
        let kind = AssetKind::parse(&self.kind)
            .ok_or_else(|| anyhow!("未知资产类型：{}", self.kind))?;
        let meta: AssetSummary = serde_json::from_str(&self.meta_json)
            .with_context(|| format!("解析资产元数据失败（{}）", self.id))?;
        let files: Vec<StoredLocalFile> = serde_json::from_str(&self.files_json)
            .with_context(|| format!("解析资产文件列表失败（{}）", self.id))?;
        let groups: Vec<String> = serde_json::from_str(&self.groups_json)
            .with_context(|| format!("解析资产通道列表失败（{}）", self.id))?;
        Ok(LocalAssetRecord {
            id: self.id,
            provider: self.provider,
            asset_id: self.asset_id,
            title: self.title,
            kind,
            resolution: self.resolution,
            format: self.format,
            dest_rel: self.dest_rel,
            size_bytes: self.size_bytes.max(0) as u64,
            file_count: self.file_count.max(0) as usize,
            cover_file: self.cover_file,
            meta,
            files,
            groups,
            downloaded_at: self.downloaded_at,
            updated_at: self.updated_at,
        })
    }
}

fn read_job_header(row: &Row<'_>) -> rusqlite::Result<JobHeader> {
    Ok(JobHeader {
        id: row.get(0)?,
        spec_json: row.get(1)?,
        status: row.get(2)?,
        error: row.get(3)?,
        total_bytes: row.get(4)?,
        downloaded_bytes: row.get(5)?,
        total_files: row.get(6)?,
        completed_files: row.get(7)?,
        current_file: row.get(8)?,
        created_at: row.get(9)?,
        started_at: row.get(10)?,
        finished_at: row.get(11)?,
    })
}

fn read_job_file(row: &Row<'_>) -> rusqlite::Result<JobFile> {
    let archive_json: Option<String> = row.get(7)?;
    let archive = archive_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<ArchivePlan>(raw).ok());
    Ok(JobFile {
        rel_path: row.get(0)?,
        url: row.get(1)?,
        size: row.get::<_, i64>(2)?.max(0) as u64,
        md5: row.get(3)?,
        group: row.get(4)?,
        status: row.get(5)?,
        error: row.get(6)?,
        archive,
        auth: row.get(8)?,
        referer: row.get(9)?,
    })
}

fn read_library_row(row: &Row<'_>) -> rusqlite::Result<LibraryRow> {
    Ok(LibraryRow {
        id: row.get(0)?,
        provider: row.get(1)?,
        asset_id: row.get(2)?,
        title: row.get(3)?,
        kind: row.get(4)?,
        resolution: row.get(5)?,
        format: row.get(6)?,
        dest_rel: row.get(7)?,
        size_bytes: row.get(8)?,
        file_count: row.get(9)?,
        cover_file: row.get(10)?,
        meta_json: row.get(11)?,
        files_json: row.get(12)?,
        groups_json: row.get(13)?,
        downloaded_at: row.get(14)?,
        updated_at: row.get(15)?,
    })
}

fn ensure_column(conn: &Connection, table: &str, column: &str, ddl: &str) -> Result<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let exists = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .filter_map(std::result::Result::ok)
        .any(|name| name == column);
    drop(stmt);
    if !exists {
        conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {ddl}"))?;
    }
    Ok(())
}

const JOB_COLUMNS: &str = "id, spec_json, status, error, total_bytes, downloaded_bytes, total_files, completed_files, current_file, created_at, started_at, finished_at";
const LIBRARY_COLUMNS: &str = "id, provider, asset_id, title, kind, resolution, format, dest_rel, size_bytes, file_count, cover_file, meta_json, files_json, groups_json, downloaded_at, updated_at";
const EXTERNAL_CALL_COLUMNS: &str = "id, ts, caller, transport, method, path, action, query, status, ok, duration_ms, result_count, user_agent, error";

fn read_external_call(row: &Row<'_>) -> rusqlite::Result<ExternalCallLog> {
    Ok(ExternalCallLog {
        id: row.get(0)?,
        ts: row.get(1)?,
        caller: row.get(2)?,
        transport: row.get(3)?,
        method: row.get(4)?,
        path: row.get(5)?,
        action: row.get(6)?,
        query: row.get(7)?,
        status: row.get(8)?,
        ok: row.get::<_, i64>(9)? != 0,
        duration_ms: row.get(10)?,
        result_count: row.get(11)?,
        user_agent: row.get(12)?,
        error: row.get(13)?,
    })
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("无法创建数据库目录 {}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("无法打开 SQLite 数据库 {}", path.display()))?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA).context("初始化数据库表结构失败")?;
        // Lightweight migrations for databases created by earlier versions.
        ensure_column(&conn, "job_files", "archive_json", "TEXT")?;
        ensure_column(&conn, "job_files", "auth_kind", "TEXT")?;
        ensure_column(&conn, "job_files", "referer", "TEXT")?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>> {
        self.conn.lock().map_err(|_| anyhow!("数据库锁异常"))
    }

    // ---------- Jobs ----------

    pub fn recover_interrupted_jobs(&self, now: i64) -> Result<usize> {
        let conn = self.lock()?;
        let changed = conn.execute(
            "UPDATE jobs SET status = 'failed', error = ?, finished_at = ?, current_file = NULL WHERE status IN ('queued', 'running', 'verifying')",
            params!["应用重启导致任务中断，可点击重试", now],
        )?;
        Ok(changed)
    }

    pub fn insert_job(&self, job: &DownloadJob) -> Result<()> {
        let spec_json = serde_json::to_string(&job.spec)?;
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO jobs (id, spec_json, status, error, total_bytes, downloaded_bytes, total_files, completed_files, current_file, created_at, started_at, finished_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                job.id,
                spec_json,
                job.status,
                job.error,
                job.total_bytes as i64,
                job.downloaded_bytes as i64,
                job.total_files as i64,
                job.completed_files as i64,
                job.current_file,
                job.created_at,
                job.started_at,
                job.finished_at,
            ],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO job_files (job_id, seq, rel_path, url, size, md5, group_name, status, error, archive_json, auth_kind, referer) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            for (seq, file) in job.files.iter().enumerate() {
                let archive_json = file
                    .archive
                    .as_ref()
                    .and_then(|plan| serde_json::to_string(plan).ok());
                stmt.execute(params![
                    job.id,
                    seq as i64,
                    file.rel_path,
                    file.url,
                    file.size as i64,
                    file.md5,
                    file.group,
                    file.status,
                    file.error,
                    archive_json,
                    file.auth,
                    file.referer,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn load_job_files(&self, conn: &Connection, job_id: &str) -> Result<Vec<JobFile>> {
        let mut stmt = conn.prepare(
            "SELECT rel_path, url, size, md5, group_name, status, error, archive_json, auth_kind, referer FROM job_files WHERE job_id = ?1 ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map(params![job_id], read_job_file)?;
        let mut files = Vec::new();
        for row in rows {
            files.push(row?);
        }
        Ok(files)
    }

    pub fn get_job(&self, id: &str) -> Result<Option<DownloadJob>> {
        let conn = self.lock()?;
        let sql = format!("SELECT {JOB_COLUMNS} FROM jobs WHERE id = ?1");
        let header = conn
            .query_row(&sql, params![id], read_job_header)
            .optional()?;
        let Some(header) = header else {
            return Ok(None);
        };
        let files = self.load_job_files(&conn, &header.id)?;
        Ok(Some(header.into_job(files)?))
    }

    pub fn list_jobs(&self, limit: usize) -> Result<Vec<DownloadJob>> {
        let conn = self.lock()?;
        let sql = format!("SELECT {JOB_COLUMNS} FROM jobs ORDER BY created_at DESC, rowid DESC LIMIT ?1");
        let mut stmt = conn.prepare(&sql)?;
        let headers: Vec<JobHeader> = stmt
            .query_map(params![limit as i64], read_job_header)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        let mut jobs = Vec::with_capacity(headers.len());
        for header in headers {
            let files = self.load_job_files(&conn, &header.id)?;
            jobs.push(header.into_job(files)?);
        }
        Ok(jobs)
    }

    pub fn count_active_jobs(&self) -> Result<usize> {
        let conn = self.lock()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM jobs WHERE status IN ('queued', 'running', 'verifying')",
            [],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    pub fn mark_job_running(&self, id: &str, started_at: i64) -> Result<()> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE jobs SET status = 'running', started_at = ?2, error = NULL, current_file = NULL WHERE id = ?1",
            params![id, started_at],
        )?;
        Ok(())
    }

    pub fn update_job_status(&self, id: &str, status: &str, error: Option<&str>) -> Result<()> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE jobs SET status = ?2, error = ?3 WHERE id = ?1",
            params![id, status, error],
        )?;
        Ok(())
    }

    pub fn update_job_file_status(
        &self,
        job_id: &str,
        rel_path: &str,
        status: &str,
        error: Option<&str>,
    ) -> Result<()> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE job_files SET status = ?3, error = ?4 WHERE job_id = ?1 AND rel_path = ?2",
            params![job_id, rel_path, status, error],
        )?;
        Ok(())
    }

    pub fn finish_job(
        &self,
        id: &str,
        status: &str,
        error: Option<&str>,
        total_bytes: u64,
        downloaded_bytes: u64,
        total_files: usize,
        completed_files: usize,
        finished_at: i64,
    ) -> Result<()> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE jobs SET status = ?2, error = ?3, total_bytes = ?4, downloaded_bytes = ?5, total_files = ?6, completed_files = ?7, current_file = NULL, finished_at = ?8 WHERE id = ?1",
            params![
                id,
                status,
                error,
                total_bytes as i64,
                downloaded_bytes as i64,
                total_files as i64,
                completed_files as i64,
                finished_at,
            ],
        )?;
        Ok(())
    }

    /// Deletes a job only if it is no longer active. Returns true when deleted.
    pub fn delete_job(&self, id: &str) -> Result<bool> {
        let conn = self.lock()?;
        let changed = conn.execute(
            "DELETE FROM jobs WHERE id = ?1 AND status IN ('completed', 'failed', 'cancelled')",
            params![id],
        )?;
        Ok(changed > 0)
    }

    pub fn delete_terminal_jobs(&self) -> Result<usize> {
        let conn = self.lock()?;
        let changed = conn.execute(
            "DELETE FROM jobs WHERE status IN ('completed', 'failed', 'cancelled')",
            [],
        )?;
        Ok(changed)
    }

    // ---------- Library ----------

    pub fn upsert_library_asset(&self, asset: &LocalAssetRecord) -> Result<()> {
        let meta_json = serde_json::to_string(&asset.meta)?;
        let files_json = serde_json::to_string(&asset.files)?;
        let groups_json = serde_json::to_string(&asset.groups)?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO library_assets (id, provider, asset_id, title, kind, resolution, format, dest_rel, size_bytes, file_count, cover_file, meta_json, files_json, groups_json, downloaded_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
             ON CONFLICT(id) DO UPDATE SET
                provider = excluded.provider,
                asset_id = excluded.asset_id,
                title = excluded.title,
                kind = excluded.kind,
                resolution = excluded.resolution,
                format = excluded.format,
                dest_rel = excluded.dest_rel,
                size_bytes = excluded.size_bytes,
                file_count = excluded.file_count,
                cover_file = excluded.cover_file,
                meta_json = excluded.meta_json,
                files_json = excluded.files_json,
                groups_json = excluded.groups_json,
                updated_at = excluded.updated_at",
            params![
                asset.id,
                asset.provider,
                asset.asset_id,
                asset.title,
                asset.kind.as_str(),
                asset.resolution,
                asset.format,
                asset.dest_rel,
                asset.size_bytes as i64,
                asset.file_count as i64,
                asset.cover_file,
                meta_json,
                files_json,
                groups_json,
                asset.downloaded_at,
                asset.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_library_records(&self) -> Result<Vec<LocalAssetRecord>> {
        let conn = self.lock()?;
        let sql = format!(
            "SELECT {LIBRARY_COLUMNS} FROM library_assets ORDER BY downloaded_at DESC, title COLLATE NOCASE ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows: Vec<LibraryRow> = stmt
            .query_map([], read_library_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        let mut records = Vec::with_capacity(rows.len());
        for row in rows {
            records.push(row.into_record()?);
        }
        Ok(records)
    }

    pub fn get_library_record(&self, id: &str) -> Result<Option<LocalAssetRecord>> {
        let conn = self.lock()?;
        let sql = format!("SELECT {LIBRARY_COLUMNS} FROM library_assets WHERE id = ?1");
        let row = conn
            .query_row(&sql, params![id], read_library_row)
            .optional()?;
        match row {
            Some(row) => Ok(Some(row.into_record()?)),
            None => Ok(None),
        }
    }

    pub fn delete_library_record(&self, id: &str) -> Result<bool> {
        let conn = self.lock()?;
        let changed = conn.execute("DELETE FROM library_assets WHERE id = ?1", params![id])?;
        Ok(changed > 0)
    }

    pub fn library_totals(&self) -> Result<(usize, u64)> {
        let conn = self.lock()?;
        let (count, bytes): (i64, i64) = conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM library_assets",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok((count.max(0) as usize, bytes.max(0) as u64))
    }

    // ---------- External call log ----------

    pub fn insert_external_call(&self, call: &ExternalCallLog) -> Result<i64> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO external_calls (ts, caller, transport, method, path, action, query, status, ok, duration_ms, result_count, user_agent, error)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                call.ts,
                call.caller,
                call.transport,
                call.method,
                call.path,
                call.action,
                call.query,
                call.status,
                if call.ok { 1_i64 } else { 0_i64 },
                call.duration_ms,
                call.result_count,
                call.user_agent,
                call.error,
            ],
        )?;
        let id = conn.last_insert_rowid();
        if id as usize > MAX_STORED_CALLS {
            conn.execute(
                "DELETE FROM external_calls WHERE id NOT IN (SELECT id FROM external_calls ORDER BY id DESC LIMIT ?1)",
                params![MAX_STORED_CALLS as i64],
            )?;
        }
        Ok(id)
    }

    pub fn list_external_calls(
        &self,
        limit: usize,
        caller: Option<&str>,
        transport: Option<&str>,
    ) -> Result<Vec<ExternalCallLog>> {
        let conn = self.lock()?;
        let caller = caller.map(str::trim).filter(|value| !value.is_empty());
        let transport = transport.map(str::trim).filter(|value| !value.is_empty());
        let sql = format!(
            "SELECT {EXTERNAL_CALL_COLUMNS} FROM external_calls
             WHERE (?1 IS NULL OR caller = ?1) AND (?2 IS NULL OR transport = ?2)
             ORDER BY id DESC LIMIT ?3"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params![caller, transport, limit.clamp(1, 1000) as i64],
            read_external_call,
        )?;
        let mut calls = Vec::new();
        for row in rows {
            calls.push(row?);
        }
        Ok(calls)
    }

    pub fn external_call_stats(&self) -> Result<ExternalCallStats> {
        let conn = self.lock()?;
        let (total, ok, rest_calls, mcp_calls, caller_count): (i64, i64, i64, i64, i64) =
            conn.query_row(
                "SELECT COUNT(*),
                        COALESCE(SUM(CASE WHEN ok != 0 THEN 1 ELSE 0 END), 0),
                        COALESCE(SUM(CASE WHEN transport = 'rest' THEN 1 ELSE 0 END), 0),
                        COALESCE(SUM(CASE WHEN transport = 'mcp' THEN 1 ELSE 0 END), 0),
                        COUNT(DISTINCT caller)
                 FROM external_calls",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )?;
        let mut stmt = conn.prepare(
            "SELECT caller, COUNT(*) AS n, MAX(ts) FROM external_calls
             GROUP BY caller ORDER BY n DESC, MAX(ts) DESC LIMIT 100",
        )?;
        let callers = stmt
            .query_map([], |row| {
                Ok(CallerStat {
                    caller: row.get(0)?,
                    count: row.get::<_, i64>(1)?.max(0) as usize,
                    last_ts: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let total = total.max(0) as usize;
        let ok = ok.max(0) as usize;
        Ok(ExternalCallStats {
            total,
            ok,
            failed: total.saturating_sub(ok),
            rest_calls: rest_calls.max(0) as usize,
            mcp_calls: mcp_calls.max(0) as usize,
            caller_count: caller_count.max(0) as usize,
            callers,
        })
    }

    pub fn clear_external_calls(&self) -> Result<usize> {
        let conn = self.lock()?;
        Ok(conn.execute("DELETE FROM external_calls", [])?)
    }
}