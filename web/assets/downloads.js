import { api } from './api.js';
import {
  icon, esc, formatBytes, formatSpeed, formatInt, timeAgo, clamp, kindLabel,
  formatResolutionLabel, fileBaseName, toast,
} from './ui.js';

const STATUS_META = {
  queued: { label: '排队中', short: '等待中' },
  running: { label: '下载中', short: '下载中' },
  verifying: { label: '校验与归档', short: '归档中' },
  completed: { label: '已完成', short: '已完成' },
  failed: { label: '下载失败', short: '失败' },
  cancelled: { label: '已取消', short: '已取消' },
};

const PAGE_HTML = `
<section class="downloads-page page-enter">
  <div class="page-head">
    <div>
      <div class="eyebrow">DOWNLOAD QUEUE</div>
      <h1>下载队列</h1>
      <p>所有抓取任务都在这里实时推进：支持并发控制、断点续传、失败重试、取消与 MD5 完整性校验。</p>
    </div>
    <div class="page-actions">
      <button class="btn ghost small" id="clear-finished-btn" type="button">${icon('trash', 14)} 清除已结束任务</button>
    </div>
  </div>
  <div class="stat-row" id="download-stats"></div>
  <div class="jobs-list" id="jobs-list" aria-live="polite"></div>
</section>`;

export function renderDownloads(root, ctx) {
  root.innerHTML = PAGE_HTML;
  root.onclick = async (event) => {
    if (event.target.closest('#empty-go-discover')) {
      ctx.navigate('discover');
      return;
    }
    if (event.target.closest('#clear-finished-btn')) {
      await clearFinished(ctx, event.target.closest('#clear-finished-btn'));
      return;
    }
    const btn = event.target.closest('[data-job-action]');
    if (!btn) return;
    const action = btn.dataset.jobAction;
    const id = btn.dataset.id;
    if (!id) return;

    if (action === 'open') {
      ctx.openLocalAsset(id);
      return;
    }

    btn.disabled = true;
    try {
      if (action === 'cancel') {
        await api(`/api/downloads/${encodeURIComponent(id)}/cancel`, { method: 'POST' });
        toast('已请求取消，正在清理暂存文件…', 'info');
      } else if (action === 'retry') {
        await api(`/api/downloads/${encodeURIComponent(id)}/retry`, { method: 'POST' });
        toast('任务已重新加入下载队列', 'success');
      } else if (action === 'delete') {
        await api(`/api/downloads/${encodeURIComponent(id)}`, { method: 'DELETE' });
        toast('任务记录已移除', 'info');
      }
      await ctx.refreshJobs();
    } catch (err) {
      toast(err?.message || '操作失败', 'error');
      btn.disabled = false;
    }
  };
  updateDownloadsView(ctx);
}

async function clearFinished(ctx, btn) {
  btn.disabled = true;
  try {
    const res = await api('/api/downloads/clear-finished', { method: 'POST' });
    toast(res.deleted > 0 ? `已清除 ${res.deleted} 条任务记录` : '没有可清除的任务记录', 'info');
    await ctx.refreshJobs();
  } catch (err) {
    toast(err?.message || '清除失败', 'error');
  } finally {
    btn.disabled = false;
  }
}

function isActive(job) {
  return ['queued', 'running', 'verifying'].includes(job.status);
}

export function updateDownloadsView(ctx) {
  if (ctx.state.page !== 'downloads') return;
  const statsEl = document.getElementById('download-stats');
  const listEl = document.getElementById('jobs-list');
  if (!statsEl || !listEl) return;

  const jobs = ctx.state.jobs || [];
  const active = jobs.filter(isActive);
  const completed = jobs.filter((j) => j.status === 'completed');
  const failed = jobs.filter((j) => ['failed', 'cancelled'].includes(j.status));
  const terminal = jobs.length - active.length;
  const totalBytes = completed.reduce((sum, j) => sum + (j.total_bytes || 0), 0);

  statsEl.innerHTML = `
    <div class="stat-card">
      <span class="stat-label">进行中</span>
      <div class="stat-value">${active.length}<small>个任务</small></div>
      <span class="stat-foot">${active.filter((j) => j.status === 'queued').length} 个在排队 · 并发上限 ${ctx.state.overview?.max_concurrent_downloads ?? ctx.state.overview?.concurrency ?? ctx.state.settings?.max_concurrent_downloads ?? 2}</span>
    </div>
    <div class="stat-card">
      <span class="stat-label">已完成</span>
      <div class="stat-value">${completed.length}<small>个任务</small></div>
      <span class="stat-foot">累计写入 ${formatBytes(totalBytes)} 到本地资产库</span>
    </div>
    <div class="stat-card">
      <span class="stat-label">失败 / 已取消</span>
      <div class="stat-value">${failed.length}<small>个任务</small></div>
      <span class="stat-foot">${failed.length ? '可一键重试，已完成的文件会重新校验' : '没有需要处理的异常任务'}</span>
    </div>`;

  const clearBtn = document.getElementById('clear-finished-btn');
  if (clearBtn) {
    clearBtn.disabled = terminal === 0;
    clearBtn.innerHTML = `${icon('trash', 14)} 清除已结束任务${terminal ? ` (${terminal})` : ''}`;
  }

  if (!jobs.length) {
    listEl.innerHTML = `
      <div class="state-box jobs-empty">
        <div class="state-icon">${icon('download', 30)}</div>
        <h3>下载队列是空的</h3>
        <p>去「发现资源」挑选一张 PBR 贴图或一个 3D 模型，配置分辨率、格式与通道后即可加入队列。</p>
        <button class="btn primary" id="empty-go-discover" type="button">去发现资源 ${icon('arrowRight', 15)}</button>
      </div>`;
    return;
  }

  const order = { running: 0, verifying: 1, queued: 2, failed: 3, cancelled: 4, completed: 5 };
  const sorted = [...jobs].sort((a, b) => {
    const diff = (order[a.status] ?? 9) - (order[b.status] ?? 9);
    return diff !== 0 ? diff : b.created_at - a.created_at;
  });
  listEl.innerHTML = sorted.map((job) => jobCardHtml(job, ctx)).join('');
}

function jobCardHtml(job, ctx) {
  const meta = STATUS_META[job.status] || { label: job.status, short: job.status };
  const total = job.total_bytes || 0;
  const downloaded = Math.min(job.downloaded_bytes || 0, total || job.downloaded_bytes || 0);
  let pct = 0;
  if (job.status === 'completed') pct = 100;
  else if (total > 0) pct = clamp((downloaded / total) * 100, 0, 100);
  if (job.status === 'running' && downloaded > 0 && pct < 0.5) pct = 0.5;
  const pctLabel = job.status === 'completed' ? '100' : pct > 0 && pct < 1 ? pct.toFixed(1) : String(Math.round(pct));
  const spec = job.spec;
  const asset = spec.asset;
  const groupsText = asset.kind === 'texture'
    ? `${spec.groups.length} 个通道`
    : `${spec.format.toUpperCase()} 文件包`;

  let details = '';
  if (job.status === 'running') {
    details = `
      <div class="job-stats">
        <span class="mono">${formatBytes(downloaded)} / ${formatBytes(total)} · ${pctLabel}%</span>
        <span class="job-speed">${job.speed_bps ? `${formatSpeed(job.speed_bps)}` : '计算速度中…'}</span>
        <span class="job-files">${job.completed_files}/${job.total_files} 个文件</span>
      </div>
      <div class="job-current">${job.current_file ? `${icon('download', 13)} 正在下载 <span class="mono">${esc(fileBaseName(job.current_file))}</span>` : '正在初始化下载…'}</div>`;
  } else if (job.status === 'queued') {
    details = `<div class="job-stats"><span>${job.total_files} 个文件 · ${formatBytes(total)}</span><span>等待空闲下载槽位</span></div>`;
  } else if (job.status === 'verifying') {
    details = `<div class="job-stats"><span class="mono">${formatBytes(total)} · ${job.total_files} 个文件已下载</span><span>正在写入元数据并归档到资产库…</span></div>`;
  } else if (job.status === 'completed') {
    details = `
      <div class="job-stats">
        <span class="mono">${formatBytes(total)} · ${job.total_files} 个文件</span>
        <span>${esc(timeAgo(job.finished_at))}完成</span>
        <span class="job-ok">${icon('shield', 13)} MD5 校验通过</span>
      </div>`;
  } else if (job.status === 'failed') {
    details = `
      <div class="job-stats"><span>${job.completed_files}/${job.total_files} 个文件已完成</span><span>${esc(timeAgo(job.finished_at))}</span></div>
      <div class="job-error">${icon('alert', 14)} <span>${esc(job.error || '下载失败，请重试')}</span></div>`;
  } else {
    details = `<div class="job-stats"><span>已完成 ${job.completed_files}/${job.total_files} 个文件</span><span>${esc(timeAgo(job.finished_at))}</span></div>`;
  }

  let actions = '';
  if (job.status === 'running' || job.status === 'queued') {
    actions = `<button class="btn ghost small" data-job-action="cancel" data-id="${esc(job.id)}" type="button">${icon('close', 14)} 取消</button>`;
  } else if (job.status === 'verifying') {
    actions = `<span class="job-archiving"><span class="btn-spinner"></span> 归档中</span>`;
  } else if (job.status === 'failed' || job.status === 'cancelled') {
    actions = `
      <button class="btn primary small" data-job-action="retry" data-id="${esc(job.id)}" type="button">${icon('refresh', 14)} 重试</button>
      <button class="btn icon-ghost small" data-job-action="delete" data-id="${esc(job.id)}" type="button" title="移除记录" aria-label="移除记录">${icon('trash', 15)}</button>`;
  } else if (job.status === 'completed') {
    actions = `
      <button class="btn primary small" data-job-action="open" data-id="${esc(spec.local_id)}" type="button">查看资产 ${icon('arrowRight', 14)}</button>
      <button class="btn icon-ghost small" data-job-action="delete" data-id="${esc(job.id)}" type="button" title="移除记录" aria-label="移除记录">${icon('trash', 15)}</button>`;
  }

  return `
  <article class="job-card status-${esc(job.status)}">
    <div class="job-thumb">
      ${asset.thumbnail_url
        ? `<img src="${esc(asset.thumbnail_url)}" alt="${esc(asset.name)}" loading="lazy">`
        : `<span class="thumb-fallback">${icon(asset.kind === 'model' ? 'cube' : 'texture', 24)}</span>`}
      <span class="job-thumb-kind">${asset.kind === 'model' ? '模型' : '贴图'}</span>
    </div>
    <div class="job-main">
      <div class="job-title-row">
        <h3 title="${esc(asset.name)}">${esc(asset.name)}</h3>
        <span class="status-badge ${esc(job.status)}"><i></i>${esc(meta.label)}</span>
      </div>
      <div class="job-spec">
        <span>${esc(kindLabel(asset.kind))}</span>
        <span>${esc(formatResolutionLabel(spec.resolution))}</span>
        <span>${esc(spec.format.toUpperCase())}</span>
        <span>${esc(groupsText)}</span>
        <span class="mono job-id">#${esc(job.id.slice(0, 6))}</span>
      </div>
      <div class="progress ${esc(job.status)}" role="progressbar" aria-valuenow="${Math.round(pct)}" aria-valuemin="0" aria-valuemax="100">
        <span style="width:${pct}%"></span>
      </div>
      ${details}
    </div>
    <div class="job-actions">${actions}</div>
  </article>`;
}