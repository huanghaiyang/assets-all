import { api } from './api.js';
import { icon, esc, formatBytes, formatInt, toast } from './ui.js';
import { verifyLibrary } from './library.js';

const CACHE_HOUR_OPTIONS = [1, 3, 6, 12, 24, 72];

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
        <p>查看本地存储位置、调整下载并发与目录缓存策略，并对资产库进行日常维护。所有修改都会立即写入本地配置文件。</p>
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
        <p class="about-note">${icon('info', 14)} 素材来自 Poly Haven、ambientCG、Poly Pizza 与 Sketchfab，请始终遵守各来源站点的许可条款、署名要求与下载频率限制。</p>
      </div>
    </div>
  </section>`;

  root.onclick = async (event) => {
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