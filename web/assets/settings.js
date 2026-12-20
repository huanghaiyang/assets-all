import { api } from './api.js';
import { icon, esc, formatBytes, formatDate, formatInt, toast, confirmDialog } from './ui.js';
import { verifyLibrary } from './library.js';

const CACHE_HOUR_OPTIONS = [1, 3, 6, 12, 24, 72];

let selectedMigrationFile = null;
let lastRelocateTarget = '';
let lastRelocateResult = null;
let lastImportResult = null;

export async function renderSettings(root, ctx) {
  if (!ctx.state.settings) {
    root.innerHTML = `
      <section class="settings-page page-enter">
        <div class="page-head"><div><div class="eyebrow">PREFERENCES & STORAGE</div><h1>设置</h1></div></div>
        <div class="state-box"><span class="spinner"></span><p>正在读取运行配置…</p></div>
      </section>`;
  }

  let view = ctx.state.settings;
  try {
    view = await api('/api/settings');
    ctx.state.settings = view;
  } catch (err) {
    if (ctx.state.page !== 'settings') return;
    if (!view) {
      root.innerHTML = `
        <section class="settings-page page-enter">
          <div class="page-head"><div><div class="eyebrow">PREFERENCES & STORAGE</div><h1>设置</h1></div></div>
          <div class="state-box error-state">
            <div class="state-icon">${icon('alert', 28)}</div>
            <h3>无法读取设置</h3>
            <p>${esc(err?.message || '请求失败')}</p>
            <button class="btn ghost" id="settings-retry" type="button">${icon('refresh', 15)} 重试</button>
          </div>
        </section>`;
      root.onclick = (event) => {
        if (event.target.closest('#settings-retry')) renderSettings(root, ctx);
      };
      return;
    }
  }
  if (ctx.state.page !== 'settings') return;
  paintSettings(root, ctx);
}

function paintSettings(root, ctx) {
  const s = ctx.state.settings;
  if (!s) return;
  const hourOptions = [...new Set([...CACHE_HOUR_OPTIONS, Number(s.catalog_cache_hours)])].sort((a, b) => a - b);

  root.innerHTML = `
  <section class="settings-page page-enter">
    <div class="page-head">
      <div>
        <div class="eyebrow">PREFERENCES & STORAGE</div>
        <h1>设置</h1>
        <p>查看本地存储位置、调整下载并发与目录缓存策略、迁移资产库与迁移包，并对资产库进行日常维护。所有修改都会立即写入本地配置文件。</p>
      </div>
    </div>

    <div class="settings-grid">
      <div class="settings-card">
        <div class="settings-card-head">
          <div class="settings-icon">${icon('folder', 20)}</div>
          <div>
            <h3>存储与目录</h3>
            <p>配置、数据库、缓存与资产全部保存在本机，不会上传到任何第三方服务。</p>
          </div>
        </div>
        <div class="setting-row stacked">
          <div><strong>本地资产库</strong><span>贴图、模型、封面与离线元数据</span></div>
          <code class="path-value">${esc(s.library_root)}</code>
        </div>
        <div class="setting-row stacked">
          <div><strong>数据目录</strong><span>SQLite 索引与来源目录缓存</span></div>
          <code class="path-value">${esc(s.data_dir)}</code>
        </div>
        <div class="setting-row stacked">
          <div><strong>配置文件</strong><span>并发、缓存时长与启动参数</span></div>
          <code class="path-value">${esc(s.config_path)}</code>
        </div>
        <div class="setting-actions">
          <button class="btn ghost small" data-open-dir="library" type="button">${icon('folder', 14)} 打开资产库目录</button>
          <button class="btn ghost small" data-open-dir="data" type="button">${icon('folder', 14)} 打开数据目录</button>
          <button class="btn ghost small" data-open-dir="home" type="button">${icon('folder', 14)} 打开主目录</button>
        </div>
      </div>

      <div class="settings-card">
        <div class="settings-card-head">
          <div class="settings-icon">${icon('download', 20)}</div>
          <div>
            <h3>下载与目录缓存</h3>
            <p>并发数调整后立即生效；目录缓存超过时长后会在下次访问时自动向来源刷新。</p>
          </div>
        </div>
        <div class="setting-row">
          <div><strong>并发下载任务</strong><span>同时运行的下载任务数量（1–4）</span></div>
          <div class="seg compact" id="concurrency-seg">
            ${[1, 2, 3, 4].map((n) => `<button type="button" class="seg-btn ${Number(s.max_concurrent_downloads) === n ? 'active' : ''}" data-concurrency="${n}">${n}</button>`).join('')}
          </div>
        </div>
        <div class="setting-row">
          <div><strong>目录缓存时长</strong><span>超过时长后自动重新抓取来源目录</span></div>
          <label class="select-wrap" aria-label="目录缓存时长">
            <select id="setting-cache-hours" class="select compact">
              ${hourOptions.map((h) => `<option value="${h}" ${Number(s.catalog_cache_hours) === h ? 'selected' : ''}>${h} 小时</option>`).join('')}
            </select>
          </label>
        </div>
        <div class="setting-row">
          <div><strong>来源目录缓存</strong><span>${formatInt(s.catalog_cache_files)} 个缓存文件 · ${formatBytes(s.catalog_cache_bytes)}</span></div>
          <button class="btn ghost small" data-settings-action="refresh-cache" type="button">${icon('refresh', 14)} 立即刷新目录</button>
        </div>
      </div>

      <div class="settings-card migration-card">
        <div class="settings-card-head">
          <div class="settings-icon">${icon('archive', 20)}</div>
          <div>
            <h3>数据迁移</h3>
            <p>支持把资产库在线迁移到新的本地目录（立即生效、无需重启），或把资产库、索引与可选凭证打包为 ZIP 迁移包，在另一台设备上导入恢复。</p>
          </div>
        </div>
        <div class="migration-grid">
          <div class="migration-pane">
            <div class="migration-pane-head">
              <div>
                <h4>${icon('move', 15)} 迁移资产库位置</h4>
                <p>完整复制当前资产库到新目录并逐个校验文件，成功后写入配置、切换运行时路径并清理旧目录。</p>
              </div>
              <span class="migration-pill">${formatInt(s.library_asset_count)} 项资产 · ${formatInt(s.library_file_count)} 个文件 · ${formatBytes(s.library_bytes)}</span>
            </div>
            <div class="setting-row stacked">
              <div><strong>当前资产库路径</strong><span>迁移成功后此路径会立即更新</span></div>
              <code class="path-value">${esc(s.library_root)}</code>
            </div>
            <label class="migration-field">
              <span>目标目录（需为空目录或尚未创建；相对路径以主目录为基准）</span>
              <input class="input" id="migration-target" type="text" placeholder="例如 D:\\Assets\\polyforge-library" value="${esc(lastRelocateTarget)}" autocomplete="off" spellcheck="false">
            </label>
            <ul class="migration-steps">
              <li>${icon('check', 13)}<span>校验当前资产库的文件与索引是否齐全一致</span></li>
              <li>${icon('check', 13)}<span>复制全部资产到目标目录并逐个比对文件大小</span></li>
              <li>${icon('check', 13)}<span>写入 config.json 的 library_dir 并切换运行时路径</span></li>
              <li>${icon('check', 13)}<span>清理旧目录；清理失败时保留旧目录并提示</span></li>
            </ul>
            <div class="setting-actions">
              <button class="btn primary small" data-migration-action="relocate" type="button" ${s.active_jobs ? 'disabled' : ''}>${icon('move', 14)} 迁移资产库</button>
              <span class="migration-hint">${s.active_jobs ? `有 ${s.active_jobs} 个下载任务进行中，完成后才能迁移` : '迁移前请确认目标磁盘空间充足，且目标目录未被其他程序占用'}</span>
            </div>
            ${relocateResultHtml()}
          </div>

          <div class="migration-pane">
            <div class="migration-pane-head">
              <div>
                <h4>${icon('archive', 15)} 跨设备迁移包（导出 / 导入）</h4>
                <p>ZIP 包内包含全部资产文件、SQLite 索引记录与本地配置，可在另一台运行 PolyForge 的设备上导入。</p>
              </div>
            </div>
            <div class="migration-sub">
              <div class="migration-sub-head">
                <strong>导出迁移包</strong>
                <span>保存到 <code>${esc(s.exports_dir || 'data/exports')}</code> 并自动下载</span>
              </div>
              <div class="migration-options">
                <label class="check-row">
                  <input type="checkbox" id="migration-include-credentials">
                  <span>在迁移包中包含已配置的来源凭证（Poly Pizza API Key / Sketchfab Token）</span>
                </label>
              </div>
              <div class="setting-actions">
                <button class="btn ghost small" data-migration-action="export" type="button" ${s.active_jobs ? 'disabled' : ''}>${icon('download', 14)} 导出并下载迁移包</button>
                <span class="migration-hint" id="migration-export-status">${s.active_jobs ? '有下载任务进行中，完成后才能导出' : '导出前会校验所有本地文件是否齐全'}</span>
              </div>
            </div>
            <div class="migration-divider"></div>
            <div class="migration-sub">
              <div class="migration-sub-head">
                <strong>导入迁移包</strong>
                <span>上传其他设备导出的 ZIP；逐项校验后写入资产库与索引</span>
              </div>
              <input type="file" id="migration-file-input" accept=".zip,application/zip" hidden>
              <div class="migration-file-row">
                <button class="btn ghost small" data-migration-action="pick-file" type="button">${icon('upload', 14)} 选择迁移包</button>
                <span class="migration-file-name" id="migration-file-name">${selectedMigrationFile ? `${esc(selectedMigrationFile.name)} · ${formatBytes(selectedMigrationFile.size)}` : '尚未选择 ZIP 文件'}</span>
              </div>
              <div class="migration-options">
                <div class="migration-select-row">
                  <label for="migration-conflict">已存在资产的处理策略</label>
                  <label class="select-wrap">
                    <select id="migration-conflict" class="select compact">
                      <option value="skip">跳过已存在资产（推荐）</option>
                      <option value="overwrite">覆盖已存在资产</option>
                    </select>
                  </label>
                </div>
                <label class="check-row">
                  <input type="checkbox" id="migration-apply-credentials">
                  <span>如果迁移包包含凭证，导入后恢复到本机配置</span>
                </label>
              </div>
              <div class="setting-actions">
                <button class="btn primary small" data-migration-action="import" data-active-jobs="${s.active_jobs ? '1' : '0'}" type="button" ${selectedMigrationFile && !s.active_jobs ? '' : 'disabled'}>${icon('upload', 14)} 开始导入</button>
                <span class="migration-hint" id="migration-import-status">${s.active_jobs ? '有下载任务进行中，完成后才能导入' : '支持断点校验与单资产失败回滚，不会影响其他资产'}</span>
              </div>
              ${importResultHtml()}
            </div>
          </div>
        </div>
      </div>

      <div class="settings-card">
        <div class="settings-card-head">
          <div class="settings-icon">${icon('shield', 20)}</div>
          <div>
            <h3>资产库维护</h3>
            <p>校验本地文件是否完整、清理任务历史；这些操作不会影响已归档的资产文件。</p>
          </div>
        </div>
        <div class="setting-row">
          <div><strong>完整性校验</strong><span>逐个检查本地资产文件是否存在、大小是否与索引一致</span></div>
          <button class="btn ghost small" data-settings-action="verify" type="button">${icon('shield', 14)} 校验本地资产</button>
        </div>
        <div class="setting-row">
          <div><strong>已结束任务记录</strong><span>清除已完成、失败与已取消的任务记录（不删除本地资产）</span></div>
          <button class="btn ghost small" data-settings-action="clear-jobs" type="button">${icon('trash', 14)} 清除已结束任务</button>
        </div>
        <div class="setting-row">
          <div><strong>当前运行状态</strong><span>${s.active_jobs ? `有 ${s.active_jobs} 个下载任务正在运行` : '当前没有进行中的下载任务'}</span></div>
          <span class="status-badge ${s.active_jobs ? 'running' : 'completed'}"><i></i>${s.active_jobs ? '下载中' : '空闲'}</span>
        </div>
      </div>

      <div class="settings-card">
        <div class="settings-card-head">
          <div class="settings-icon">${icon('key', 20)}</div>
          <div>
            <h3>来源账号与 API 凭证</h3>
            <p>Poly Pizza 与 Sketchfab 需要账号凭证才能完整使用。凭证仅保存在本机配置文件中，接口不会回传明文。</p>
          </div>
        </div>
        <div class="credential-row" data-credential="poly_pizza_api_key">
          <div class="credential-head">
            <div>
              <strong>Poly Pizza API Key</strong>
              <span>用于浏览低模目录、加载缩略图与下载 GLB 模型</span>
            </div>
            <span class="status-badge ${s.poly_pizza_configured ? 'completed' : 'pending'}"><i></i>${s.poly_pizza_configured ? '已配置' : '未配置'}</span>
          </div>
          <div class="credential-input-row">
            <input class="input" type="password" data-credential-input="poly_pizza_api_key" placeholder="${s.poly_pizza_configured ? '已保存（输入新 Key 可替换）' : '粘贴 Poly Pizza API Key'}" autocomplete="off" spellcheck="false">
            <button class="btn primary small" data-credential-save="poly_pizza_api_key" type="button">保存</button>
            ${s.poly_pizza_configured ? `<button class="btn ghost small" data-credential-clear="poly_pizza_api_key" type="button">清除</button>` : ''}
          </div>
          <p class="credential-hint">在 <a href="https://poly.pizza/settings/api" target="_blank" rel="noopener">poly.pizza/settings/api</a> 创建免费 App 获取；也可通过环境变量 <code>POLY_PIZZA_API_KEY</code> 提供。</p>
        </div>
        <div class="credential-row" data-credential="sketchfab_api_token">
          <div class="credential-head">
            <div>
              <strong>Sketchfab API Token</strong>
              <span>用于下载 glTF / USDZ；浏览公开目录无需 Token</span>
            </div>
            <span class="status-badge ${s.sketchfab_configured ? 'completed' : 'pending'}"><i></i>${s.sketchfab_configured ? '已配置' : '未配置'}</span>
          </div>
          <div class="credential-input-row">
            <input class="input" type="password" data-credential-input="sketchfab_api_token" placeholder="${s.sketchfab_configured ? '已保存（输入新 Token 可替换）' : '粘贴 Sketchfab API Token'}" autocomplete="off" spellcheck="false">
            <button class="btn primary small" data-credential-save="sketchfab_api_token" type="button">保存</button>
            ${s.sketchfab_configured ? `<button class="btn ghost small" data-credential-clear="sketchfab_api_token" type="button">清除</button>` : ''}
          </div>
          <p class="credential-hint">登录后在 <a href="https://sketchfab.com/settings/password" target="_blank" rel="noopener">sketchfab.com/settings/password</a> 复制 API Token；也可通过环境变量 <code>SKETCHFAB_API_TOKEN</code> 提供。</p>
        </div>
      </div>

      <div class="settings-card about-card">
        <div class="settings-card-head">
          <div class="settings-icon amber">${icon('sparkles', 20)}</div>
          <div>
            <h3>关于 PolyForge</h3>
            <p>本地优先的 PBR 贴图与 3D 资产采集、下载、归档与预览工作台。</p>
          </div>
        </div>
        <div class="about-brand">
          <div class="about-logo">PF</div>
          <div>
            <strong>PolyForge <span>v${esc(s.version)}</span></strong>
            <p>Rust · Axum · SQLite · Three.js</p>
          </div>
        </div>
        <div class="about-facts">
          <div><span>运行平台</span><strong>${esc(s.platform)} / ${esc(s.arch)}</strong></div>
          <div><span>主目录</span><code>${esc(s.home)}</code></div>
        </div>
        <p class="about-note">${icon('info', 14)} 素材来自 Poly Haven、ambientCG、Poly Pizza、Sketchfab、CGBookcase、TextureCan、ShareTextures、Kenney 与 Smithsonian 3D，请始终遵守各来源站点的许可条款、署名要求与下载频率限制。</p>
      </div>
    </div>
  </section>`;

  root.onclick = async (event) => {
    const migrationBtn = event.target.closest('[data-migration-action]');
    if (migrationBtn) {
      await handleMigrationAction(root, ctx, migrationBtn, s);
      return;
    }

    const openBtn = event.target.closest('[data-open-dir]');
    if (openBtn) {
      try {
        await api('/api/system/open', { method: 'POST', body: { target: openBtn.dataset.openDir } });
      } catch (err) {
        toast(err?.message || '无法打开目录', 'error');
      }
      return;
    }

    const concBtn = event.target.closest('[data-concurrency]');
    if (concBtn) {
      const value = Number(concBtn.dataset.concurrency);
      if (value === Number(s.max_concurrent_downloads)) return;
      await patchSettings(root, ctx, { max_concurrent_downloads: value }, `并发下载任务已调整为 ${value}`);
      return;
    }

    const saveCredBtn = event.target.closest('[data-credential-save]');
    if (saveCredBtn) {
      const key = saveCredBtn.dataset.credentialSave;
      const input = root.querySelector(`[data-credential-input="${key}"]`);
      const value = (input?.value || '').trim();
      if (!value) {
        toast('请先粘贴要保存的凭证', 'error');
        input?.focus();
        return;
      }
      const label = key === 'poly_pizza_api_key' ? 'Poly Pizza API Key' : 'Sketchfab API Token';
      await patchSettings(root, ctx, { [key]: value }, `${label} 已保存到本机配置`);
      return;
    }
    const clearCredBtn = event.target.closest('[data-credential-clear]');
    if (clearCredBtn) {
      const key = clearCredBtn.dataset.credentialClear;
      const label = key === 'poly_pizza_api_key' ? 'Poly Pizza API Key' : 'Sketchfab API Token';
      await patchSettings(root, ctx, { [key]: '' }, `${label} 已清除`, { refreshOverview: false });
      return;
    }

    const actionBtn = event.target.closest('[data-settings-action]');
    if (!actionBtn) return;
    const action = actionBtn.dataset.settingsAction;
    if (action === 'verify') {
      await verifyLibrary(ctx);
      return;
    }
    if (action === 'clear-jobs') {
      actionBtn.disabled = true;
      try {
        const res = await api('/api/downloads/clear-finished', { method: 'POST' });
        toast(res.deleted > 0 ? `已清除 ${res.deleted} 条任务记录` : '没有可清除的任务记录', 'info');
        await ctx.refreshJobs();
      } catch (err) {
        toast(err?.message || '清除失败', 'error');
      } finally {
        actionBtn.disabled = false;
      }
      return;
    }
    if (action === 'refresh-cache') {
      actionBtn.disabled = true;
      const original = actionBtn.innerHTML;
      actionBtn.innerHTML = `<span class="btn-spinner"></span> 刷新中…`;
      try {
        const res = await api('/api/cache/refresh', { method: 'POST' });
        await ctx.refreshOverview(false);
        await ctx.refreshProviders?.(false).catch(() => {});
        const fresh = await api('/api/settings');
        ctx.state.settings = fresh;
        const results = res?.results || [];
        const failed = results.filter((r) => !r.ok);
        if (!results.length) {
          toast('来源目录已刷新', 'success');
        } else if (failed.length) {
          const names = failed.map((r) => r.provider).join('、');
          toast(`已刷新 ${results.length - failed.length} / ${results.length} 个来源；${names} 暂未刷新（请检查凭证或网络）`, 'info', 5600);
        } else {
          toast(`全部 ${results.length} 个来源目录已刷新`, 'success');
        }
        if (ctx.state.page === 'settings') paintSettings(root, ctx);
      } catch (err) {
        toast(err?.message || '刷新目录失败', 'error');
        actionBtn.disabled = false;
        actionBtn.innerHTML = original;
      }
    }
  };

  const cacheSelect = root.querySelector('#setting-cache-hours');
  cacheSelect?.addEventListener('change', async (event) => {
    const value = Number(event.target.value);
    await patchSettings(root, ctx, { catalog_cache_hours: value }, `目录缓存时长已调整为 ${value} 小时`);
  });

  const targetInput = root.querySelector('#migration-target');
  targetInput?.addEventListener('input', (event) => {
    lastRelocateTarget = event.target.value;
  });

  const fileInput = root.querySelector('#migration-file-input');
  fileInput?.addEventListener('change', () => {
    selectedMigrationFile = fileInput.files && fileInput.files[0] ? fileInput.files[0] : null;
    renderSelectedMigrationFile(root);
  });
}

function relocateResultHtml() {
  const r = lastRelocateResult;
  if (!r) return '';
  const warning = r.warning
    ? `<div class="migration-note warn">${icon('alert', 14)}<span>${esc(r.warning)}</span></div>`
    : '';
  return `<div class="migration-result ok">
    <div class="migration-result-head">${icon('check', 15)}<strong>资产库已迁移</strong><span>${r.removed_old ? '旧目录已清理' : '旧目录保留'}</span></div>
    <p>已移动 <strong>${formatInt(r.moved_assets)}</strong> 项资产、<strong>${formatInt(r.moved_files)}</strong> 个文件（${formatBytes(r.moved_bytes)}）至 <code>${esc(r.to)}</code>。</p>
    ${warning}
  </div>`;
}

function importResultHtml() {
  const r = lastImportResult;
  if (!r) return '';
  const failures = Array.isArray(r.failures) ? r.failures : [];
  const failRows = failures
    .slice(0, 6)
    .map((f) => `<li><strong>${esc(f.title || f.id || '未知资产')}</strong><span>${esc(f.error || '导入失败')}</span></li>`)
    .join('');
  const more = failures.length > 6 ? `<li class="migration-failure-more">另有 ${formatInt(failures.length - 6)} 项失败未显示</li>` : '';
  const tone = r.failed > 0 ? (r.imported > 0 ? 'warn' : 'error') : (r.imported > 0 ? 'ok' : 'muted');
  const credLine = r.package_includes_credentials
    ? `<p class="migration-result-line">${icon('key', 13)} <span>${r.applied_credentials ? '迁移包中的凭证已恢复到本机配置。' : '迁移包包含凭证，但本次未恢复到本机配置。'}</span></p>`
    : '';
  const exported = r.exported_at ? ` · 导出于 ${esc(formatDate(r.exported_at))}` : '';
  return `<div class="migration-result ${tone}">
    <div class="migration-result-head">${icon(r.failed > 0 ? 'alert' : 'check', 15)}<strong>导入完成</strong><span>包版本 v${esc(r.package_version || '—')}${exported}</span></div>
    <div class="migration-result-stats">
      <span><strong>${formatInt(r.imported)}</strong> 已导入</span>
      <span><strong>${formatInt(r.skipped)}</strong> 已跳过</span>
      <span><strong>${formatInt(r.failed)}</strong> 失败</span>
      <span>共 ${formatInt(r.total_assets)} 项 · 写入 ${formatInt(r.imported_files)} 个文件 / ${formatBytes(r.imported_bytes)}</span>
    </div>
    ${credLine}
    ${failRows ? `<ul class="migration-failures">${failRows}${more}</ul>` : ''}
  </div>`;
}

function renderSelectedMigrationFile(root) {
  const label = root.querySelector('#migration-file-name');
  const importBtn = root.querySelector('[data-migration-action="import"]');
  if (label) {
    label.textContent = selectedMigrationFile
      ? `${selectedMigrationFile.name} · ${formatBytes(selectedMigrationFile.size)}`
      : '尚未选择 ZIP 文件';
  }
  if (importBtn) {
    importBtn.disabled = !selectedMigrationFile || importBtn.dataset.activeJobs === '1';
  }
}

async function handleMigrationAction(root, ctx, button, s) {
  const action = button.dataset.migrationAction;

  if (action === 'pick-file') {
    root.querySelector('#migration-file-input')?.click();
    return;
  }

  if (action === 'export') {
    if (s.active_jobs) {
      toast('有下载任务正在进行，请等待完成后再导出迁移包', 'error');
      return;
    }
    const includeCredentials = Boolean(root.querySelector('#migration-include-credentials')?.checked);
    await executeMigrationExport(root, s, includeCredentials);
    return;
  }

  if (action === 'relocate') {
    if (s.active_jobs) {
      toast('有下载任务正在进行，请等待完成后再迁移资产库', 'error');
      return;
    }
    const input = root.querySelector('#migration-target');
    const target = (input?.value || '').trim();
    if (!target) {
      toast('请填写目标目录路径', 'error');
      input?.focus();
      return;
    }
    const currentRoot = s.library_root;
    confirmDialog({
      title: '确认迁移资产库？',
      confirmLabel: '开始迁移',
      danger: true,
      body: `
        <div class="confirm-box migration-confirm">
          <div><span>当前资产库</span><code class="confirm-path">${esc(currentRoot)}</code></div>
          <div><span>目标目录</span><code class="confirm-path">${esc(target)}</code></div>
        </div>
        <p class="confirm-warn">${icon('alert', 15)}<span>迁移会先完整复制并校验 ${formatInt(s.library_asset_count)} 项资产（${formatBytes(s.library_bytes)}），成功后再切换配置并清理旧目录。目标必须是空目录或尚未创建的路径。</span></p>`,
      onConfirm: async () => {
        const res = await api('/api/migration/relocate', { method: 'POST', body: { target_dir: target } });
        lastRelocateResult = res.result;
        lastRelocateTarget = '';
        if (res.settings) ctx.state.settings = res.settings;
        await Promise.allSettled([ctx.refreshOverview(false), ctx.reloadLibrary(), ctx.refreshProviders?.(false)]);
        if (ctx.state.page === 'settings') paintSettings(root, ctx);
        if (res.result.warning) {
          toast(`资产库已迁移，但旧目录未清理：${res.result.warning}`, 'info', 7000);
        } else {
          toast(`资产库已迁移：移动 ${formatInt(res.result.moved_files)} 个文件（${formatBytes(res.result.moved_bytes)}）`, 'success', 5200);
        }
      },
    });
    return;
  }

  if (action === 'import') {
    if (s.active_jobs) {
      toast('有下载任务正在进行，请等待完成后再导入迁移包', 'error');
      return;
    }
    const file = selectedMigrationFile;
    if (!file) {
      toast('请先选择要导入的迁移包（ZIP 文件）', 'error');
      root.querySelector('#migration-file-input')?.click();
      return;
    }
    const conflict = root.querySelector('#migration-conflict')?.value === 'overwrite' ? 'overwrite' : 'skip';
    const applyCredentials = Boolean(root.querySelector('#migration-apply-credentials')?.checked);
    lastImportResult = null;
    if (conflict === 'overwrite') {
      confirmDialog({
        title: '覆盖已存在的资产？',
        confirmLabel: '开始导入',
        danger: true,
        body: `
          <div class="confirm-box">
            <div><span>迁移包</span><strong>${esc(file.name || 'polyforge-migration.zip')}</strong><span>${formatBytes(file.size)}</span></div>
            <div><span>冲突策略</span><strong>覆盖已存在资产</strong><span>已有同名资产将备份后替换</span></div>
          </div>
          <p class="confirm-warn">${icon('alert', 15)}<span>覆盖时旧资产目录会先备份；索引更新成功后再删除备份，写入失败会自动回滚。导入期间请勿关闭服务。</span></p>`,
        onConfirm: async () => {
          await executeMigrationImport(root, ctx, file, conflict, applyCredentials);
        },
      });
    } else {
      try {
        await executeMigrationImport(root, ctx, file, conflict, applyCredentials);
      } catch (err) {
        toast(err?.message || '导入迁移包失败', 'error');
      }
    }
  }
}

async function executeMigrationExport(root, s, includeCredentials) {
  const button = root.querySelector('[data-migration-action="export"]');
  const statusEl = root.querySelector('#migration-export-status');
  if (button) {
    button.disabled = true;
    button.classList.add('is-loading');
  }
  if (statusEl) statusEl.textContent = '正在校验本地文件并打包迁移包…';

  try {
    let response;
    try {
      response = await fetch(`/api/migration/export?include_credentials=${includeCredentials ? '1' : '0'}`);
    } catch {
      throw new Error('无法连接本地 PolyForge 服务，请确认程序仍在运行');
    }
    if (!response.ok) {
      let payload = null;
      try { payload = await response.json(); } catch { payload = null; }
      throw new Error(payload?.error || `导出迁移包失败（HTTP ${response.status}）`);
    }
    const filename = response.headers.get('x-polyforge-export-filename') || 'polyforge-migration.zip';
    const assetCount = Number(response.headers.get('x-polyforge-asset-count') || 0);
    const fileCount = Number(response.headers.get('x-polyforge-file-count') || 0);
    if (statusEl) statusEl.textContent = '正在下载迁移包…';
    const blob = await response.blob();
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = filename;
    link.style.display = 'none';
    document.body.appendChild(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 5000);
    if (statusEl) {
      statusEl.textContent = `已导出 ${filename} · ${formatInt(assetCount)} 项资产 / ${formatInt(fileCount)} 个文件 · ${formatBytes(blob.size)}`;
    }
    toast(`迁移包已导出：${filename}（${formatBytes(blob.size)}）`, 'success', 5200);
  } catch (err) {
    if (statusEl) statusEl.textContent = '导出失败，请检查后重试';
    toast(err?.message || '导出迁移包失败', 'error');
  } finally {
    if (button) {
      button.disabled = Boolean(s?.active_jobs);
      button.classList.remove('is-loading');
    }
  }
}

async function executeMigrationImport(root, ctx, file, conflict, applyCredentials) {
  const button = root.querySelector('[data-migration-action="import"]');
  const statusEl = root.querySelector('#migration-import-status');
  if (button) button.disabled = true;
  if (statusEl) statusEl.textContent = '正在上传并校验迁移包…';
  try {
    const form = new FormData();
    form.append('file', file, file.name || 'polyforge-migration.zip');
    form.append('conflict', conflict);
    form.append('apply_credentials', applyCredentials ? '1' : '0');

    let response;
    try {
      response = await fetch('/api/migration/import', { method: 'POST', body: form });
    } catch {
      throw new Error('无法连接本地 PolyForge 服务，请确认程序仍在运行');
    }
    let payload = null;
    const text = await response.text();
    try { payload = text ? JSON.parse(text) : null; } catch { payload = null; }
    if (!response.ok) {
      throw new Error(payload?.error || `导入迁移包失败（HTTP ${response.status}）`);
    }
    const result = payload?.result;
    if (!result) throw new Error('导入接口未返回结果');

    lastImportResult = result;
    selectedMigrationFile = null;
    if (payload.settings) ctx.state.settings = payload.settings;
    await Promise.allSettled([ctx.refreshOverview(false), ctx.reloadLibrary(), ctx.refreshProviders?.(false)]);
    if (ctx.state.page === 'settings') paintSettings(root, ctx);

    const parts = [];
    if (result.imported) parts.push(`导入 ${formatInt(result.imported)} 项`);
    if (result.skipped) parts.push(`跳过 ${formatInt(result.skipped)} 项`);
    if (result.failed) parts.push(`失败 ${formatInt(result.failed)} 项`);
    const summary = parts.length ? parts.join('，') : '没有需要处理的新资产';
    if (result.failed) toast(`迁移包导入完成：${summary}`, 'info', 6400);
    else if (result.imported) toast(`迁移包导入完成：${summary}`, 'success', 4800);
    else toast(`迁移包导入完成：${summary}`, 'info', 4200);
  } catch (err) {
    if (statusEl) statusEl.textContent = '导入失败，可修正后重试';
    if (button) button.disabled = false;
    throw err;
  }
}

async function patchSettings(root, ctx, payload, successMessage, { refreshOverview = true } = {}) {
  try {
    const updated = await api('/api/settings', { method: 'PATCH', body: payload });
    ctx.state.settings = updated;
    toast(successMessage, 'success');
    if (refreshOverview) await ctx.refreshOverview(false).catch(() => {});
    await ctx.refreshProviders?.(false).catch(() => {});
    if (ctx.state.page === 'settings') paintSettings(root, ctx);
  } catch (err) {
    toast(err?.message || '保存设置失败', 'error');
    if (ctx.state.page === 'settings') paintSettings(root, ctx);
  }
}