import { api, assetFilesUrl } from './api.js';
import {
  icon, esc, formatBytes, formatNumber, formatInt, timeAgo, categoryLabel,
  categorySubtitle, kindLabel, formatResolutionLabel, toast,
} from './ui.js';

let drawerSeq = 0;

/* ------------------------------------------------------------------ */
/* Page rendering                                                      */
/* ------------------------------------------------------------------ */

const PAGE_HTML = `
<section class="discover-page page-enter">
  <div class="hero">
    <div class="hero-copy">
      <div class="hero-kicker" id="hero-kicker"><span class="signal-dot"></span> POLY HAVEN · CC0 OPEN ASSET LIBRARY</div>
      <h1 id="hero-title">把开放版权资产，<br><em>锻造成你的本地素材库。</em></h1>
      <p id="hero-desc">检索 Poly Haven 的 PBR 贴图与 3D 模型，按分辨率、格式与通道精确抓取。断点续传、MD5 校验、实时 PBR 预览，一次配置，直接落入本地资产库。</p>
      <div class="hero-actions">
        <button class="btn primary" id="hero-browse" type="button">开始浏览资产 ${icon('arrowDown', 16)}</button>
        <button class="btn ghost" id="hero-open-library" type="button">${icon('library', 16)} 打开本地资产库</button>
      </div>
    </div>
    <div class="hero-stats-panel">
      <div class="hero-panel-label">CATALOG / 目录概览</div>
      <div class="hero-stats-top">
        <div class="hero-stat-big">
          <strong id="hero-tex-count">—</strong>
          <span>PBR 贴图</span>
        </div>
        <div class="hero-stat-big">
          <strong id="hero-mod-count">—</strong>
          <span>3D 模型</span>
        </div>
      </div>
      <div class="hero-stats-sub">
        <div><strong id="hero-total-count">—</strong><span id="hero-total-label">CC0 资产</span></div>
        <div><strong id="hero-format-stat">16K</strong><span id="hero-format-label">最高分辨率</span></div>
        <div><strong>MD5</strong><span>完整性校验</span></div>
      </div>
      <div class="hero-cube" aria-hidden="true">
        <svg viewBox="0 0 160 160" fill="none" stroke="currentColor" stroke-width="1">
          <path d="M80 16 136 48v64l-56 32-56-32V48L80 16Z"/>
          <path d="M24 48l56 32 56-32M80 80v64"/>
          <path d="M52 32l56 32v36M108 32 52 64v36" opacity=".45"/>
          <circle cx="80" cy="80" r="5" fill="currentColor" stroke="none"/>
        </svg>
      </div>
    </div>
  </div>

  <div class="source-tabs" id="source-tabs" role="tablist" aria-label="来源站点"></div>
  <div id="source-auth-note" class="inline-warning source-auth-note" hidden></div>

  <div class="catalog-toolbar" id="catalog-filter">
    <div class="kind-tabs" id="kind-tabs" role="tablist" aria-label="资源类型">
      <button class="kind-tab active" data-kind="all" type="button">全部 <span data-count="all">—</span></button>
      <button class="kind-tab" data-kind="texture" type="button">${icon('texture', 15)} PBR 贴图 <span data-count="texture">—</span></button>
      <button class="kind-tab" data-kind="model" type="button">${icon('cube', 15)} 3D 模型 <span data-count="model">—</span></button>
    </div>
    <div class="toolbar-right">
      <label class="select-wrap" aria-label="排序方式">
        ${icon('settings', 15)}
        <select id="sort-select" class="select">
          <option value="popular">热门优先</option>
          <option value="latest">最新发布</option>
          <option value="name">名称 A–Z</option>
        </select>
      </label>
    </div>
  </div>

  <div class="category-row" id="category-row" aria-label="分类筛选"></div>

  <div class="result-line">
    <span id="result-count" class="result-count">正在准备资源目录…</span>
    <span id="cache-info" class="cache-info"></span>
  </div>
  <div id="catalog-warning" class="inline-warning" hidden></div>

  <div class="asset-grid" id="catalog-grid" aria-live="polite"></div>
  <div class="load-more-wrap">
    <button class="btn ghost load-more" id="load-more" type="button" hidden>加载更多</button>
  </div>
</section>`;

export function renderDiscover(root, ctx) {
  const cat = ctx.state.catalog;
  root.innerHTML = PAGE_HTML;

  // The top bar search is owned by app.js; just keep its value in sync here.
  const searchInput = document.getElementById('global-search');
  const searchClear = document.getElementById('search-clear');
  if (searchInput) searchInput.value = cat.q;
  searchClear?.classList.toggle('visible', Boolean(cat.q));

  document.getElementById('sort-select').value = cat.sort;

  document.getElementById('source-tabs').addEventListener('click', (event) => {
    const btn = event.target.closest('.source-tab');
    if (!btn) return;
    switchProvider(ctx, btn.dataset.provider);
  });
  document.getElementById('source-auth-note').addEventListener('click', (event) => {
    if (event.target.closest('[data-auth-settings]')) ctx.navigate('settings');
  });

  document.getElementById('kind-tabs').addEventListener('click', (event) => {
    const btn = event.target.closest('.kind-tab');
    if (!btn) return;
    const kind = btn.dataset.kind;
    if (cat.kind === kind) return;
    cat.kind = kind;
    loadCatalog(ctx, { reset: true });
  });

  document.getElementById('sort-select').addEventListener('change', (event) => {
    cat.sort = event.target.value;
    loadCatalog(ctx, { reset: true });
  });

  document.getElementById('category-row').addEventListener('click', (event) => {
    const chip = event.target.closest('.cat-chip');
    if (!chip) return;
    const value = chip.dataset.category || '';
    cat.category = cat.category === value ? '' : value;
    loadCatalog(ctx, { reset: true });
  });

  const grid = document.getElementById('catalog-grid');
  grid.addEventListener('click', (event) => {
    const retry = event.target.closest('#catalog-retry, #catalog-warning-retry');
    if (retry) {
      loadCatalog(ctx, { reset: true });
      return;
    }
    if (event.target.closest('#catalog-open-settings')) {
      ctx.navigate('settings');
      return;
    }
    const clear = event.target.closest('#clear-filter-btn');
    if (clear) {
      cat.q = '';
      cat.category = '';
      cat.kind = 'all';
      if (searchInput) searchInput.value = '';
      searchClear?.classList.remove('visible');
      loadCatalog(ctx, { reset: true });
      return;
    }
    const card = event.target.closest('.asset-card');
    if (!card) return;
    const asset = cat.items.find(
      (a) => a.id === card.dataset.id && a.kind === card.dataset.kind,
    );
    if (asset) openAssetDrawer(asset, ctx);
  });
  grid.addEventListener('keydown', (event) => {
    if (event.key !== 'Enter' && event.key !== ' ') return;
    const card = event.target.closest('.asset-card');
    if (!card) return;
    event.preventDefault();
    card.click();
  });

  document.getElementById('load-more').addEventListener('click', () => {
    if (cat.loading || cat.loadingMore || cat.items.length >= cat.total) return;
    loadCatalog(ctx, { reset: false });
  });

  document.getElementById('hero-browse').addEventListener('click', () => {
    document.getElementById('catalog-filter')?.scrollIntoView({ behavior: 'smooth', block: 'start' });
  });
  document.getElementById('hero-open-library').addEventListener('click', () => ctx.navigate('library'));

  syncCatalogControls(ctx);
  renderCatalogBody(ctx);

  if (!ctx.state.providersData && ctx.refreshProviders) {
    ctx.refreshProviders(false).then(() => {
      if (ctx.state.page !== 'discover') return;
      renderSourceTabs(ctx);
      syncCatalogControls(ctx);
      renderCatalogBody(ctx);
    }).catch(() => {});
  }

  if (!cat.loadedOnce && !cat.loading) {
    loadCatalog(ctx, { reset: true });
  }
}

export async function refreshCatalog(ctx) {
  const btn = document.getElementById('refresh-catalog-btn');
  if (btn) {
    btn.disabled = true;
    btn.classList.add('spinning');
  }
  const cat = ctx.state.catalog;
  const provider = currentProvider(ctx);
  try {
    await api(`/api/cache/refresh?provider=${encodeURIComponent(cat.provider)}`, { method: 'POST' });
    await loadCatalog(ctx, { reset: true });
    if (cat.provider === 'polyhaven') await ctx.refreshOverview(false).catch(() => {});
    if (cat.error) {
      toast(cat.error, 'error');
    } else {
      toast(`${provider.name} 目录已刷新`, 'success');
    }
  } catch (err) {
    toast(err?.message || '刷新目录失败', 'error');
  } finally {
    if (btn) {
      btn.disabled = false;
      btn.classList.remove('spinning');
    }
  }
}

/* ------------------------------------------------------------------ */
/* Providers + helpers                                                 */
/* ------------------------------------------------------------------ */

function providerInfo(ctx, id) {
  const active = ctx.state.providersData?.active || [];
  return active.find((p) => p.id === id) || null;
}

function currentProvider(ctx) {
  const id = ctx.state.catalog.provider || 'polyhaven';
  return providerInfo(ctx, id) || {
    id: 'polyhaven',
    name: 'Poly Haven',
    short_name: 'PH',
    license: 'CC0 1.0',
    kinds: ['texture', 'model'],
    requires_auth: false,
    auth_configured: true,
    auth_note: '',
    description: '检索 Poly Haven 的 PBR 贴图与 3D 模型，按分辨率、格式与通道精确抓取。断点续传、MD5 校验、实时 PBR 预览，一次配置，直接落入本地资产库。',
  };
}

function providerMeta(provider) {
  const id = provider.id;
  if (id === 'ambientcg') {
    return { kicker: 'AMBIENTCG · CC0 PBR MATERIALS & MODELS', totalLabel: 'CC0 资产', stat: '8K', statLabel: '最高分辨率' };
  }
  if (id === 'polypizza') {
    return { kicker: 'POLY PIZZA · LOW-POLY GLB LIBRARY', totalLabel: '低模资产', stat: 'GLB', statLabel: '单文件模型' };
  }
  if (id === 'sketchfab') {
    return { kicker: 'SKETCHFAB · DOWNLOADABLE 3D COMMUNITY', totalLabel: '精选模型', stat: 'glTF', statLabel: '标准模型包' };
  }
  if (id === 'cgbookcase') {
    return { kicker: 'CGBOOKCASE · CC0 PBR TEXTURE LIBRARY', totalLabel: 'CC0 贴图', stat: '6K', statLabel: '最高分辨率' };
  }
  if (id === 'texturecan') {
    return { kicker: 'TEXTURECAN · FREE PBR TEXTURES', totalLabel: 'PBR 贴图', stat: '4K', statLabel: '最高分辨率' };
  }
  if (id === 'sharetextures') {
    return { kicker: 'SHARETEXTURES · FREE PBR MATERIALS & MODELS', totalLabel: '免费资产', stat: '4K', statLabel: '贴图分辨率' };
  }
  if (id === 'kenney') {
    return { kicker: 'KENNEY · GAME-READY CC0 3D ASSETS', totalLabel: '模型资源包', stat: 'CC0', statLabel: '免费商用' };
  }
  if (id === 'smithsonian') {
    return { kicker: 'SMITHSONIAN · OPEN ACCESS 3D COLLECTION', totalLabel: '开放馆藏', stat: 'GLB', statLabel: '直接预览' };
  }
  return { kicker: 'POLY HAVEN · CC0 OPEN ASSET LIBRARY', totalLabel: 'CC0 资产', stat: '16K', statLabel: '最高分辨率' };
}

function providerAuthMissing(provider) {
  return Boolean(provider?.requires_auth && !provider.auth_configured);
}

function renderSourceTabs(ctx) {
  const el = document.getElementById('source-tabs');
  if (!el) return;
  const active = ctx.state.providersData?.active || [];
  const cat = ctx.state.catalog;
  if (!active.length) {
    el.hidden = true;
    el.innerHTML = '';
    return;
  }
  el.hidden = false;
  el.innerHTML = active.map((p) => {
    const isActive = p.id === cat.provider;
    const pending = providerAuthMissing(p);
    return `
      <button class="source-tab ${isActive ? 'active' : ''}" data-provider="${esc(p.id)}" type="button" role="tab" aria-selected="${isActive}">
        <span class="source-avatar">${esc(p.short_name || p.name.slice(0, 2).toUpperCase())}</span>
        <span class="source-tab-text">
          <strong>${esc(p.name)}</strong>
          <small>${esc(p.license)} · ${p.kinds.map((k) => k === 'model' ? '模型' : '贴图').join(' / ')}</small>
        </span>
        ${pending ? '<em class="source-auth-dot">待配置</em>' : ''}
      </button>`;
  }).join('');
}

function switchProvider(ctx, id) {
  const cat = ctx.state.catalog;
  if (!id || cat.provider === id) return;
  cat.provider = id;
  cat.category = '';
  const kinds = providerInfo(ctx, id)?.kinds || ['texture', 'model'];
  if (cat.kind !== 'all' && !kinds.includes(cat.kind)) cat.kind = 'all';
  cat.loadedOnce = false;
  renderSourceTabs(ctx);
  syncCatalogControls(ctx);
  loadCatalog(ctx, { reset: true });
}

function thumbnailUrl(asset) {
  const url = asset?.thumbnail_url || '';
  if (!url) return '/assets/favicon.svg';
  if (asset.provider === 'polypizza') {
    return `/api/providers/polypizza/image?url=${encodeURIComponent(url)}`;
  }
  return url;
}

function assetLicense(asset, ctxState) {
  const info = (ctxState?.providersData?.active || []).find((p) => p.id === asset.provider);
  return asset.license || info?.license || '请遵守来源许可';
}

function licenseCaption(asset, ctxState) {
  const license = assetLicense(asset, ctxState);
  if (/cc0/i.test(license)) return 'CC0 · 可商用';
  return license;
}

/* ------------------------------------------------------------------ */
/* Catalog data + rendering                                            */
/* ------------------------------------------------------------------ */

function assetKey(asset) {
  return `${asset.provider}:${asset.id}`;
}

export async function loadCatalog(ctx, { reset = false } = {}) {
  const cat = ctx.state.catalog;
  if (!Number.isFinite(cat.requestId)) cat.requestId = 0;
  const reqId = ++cat.requestId;

  if (reset) {
    cat.items = [];
    cat.total = 0;
    cat.facets = [];
    cat.kindCounts = { texture: 0, model: 0 };
    cat.error = null;
    cat.loadedOnce = false;
    cat.loading = true;
    cat.loadingMore = false;
  } else {
    cat.loadingMore = true;
  }
  if (ctx.state.page === 'discover') renderCatalogBody(ctx);

  const pageToLoad = reset ? 1 : (cat.page || 1) + 1;
  const params = new URLSearchParams({
    provider: cat.provider || 'polyhaven',
    kind: cat.kind,
    page: String(pageToLoad),
    page_size: String(cat.pageSize),
    sort: cat.sort,
  });
  if (cat.q.trim()) params.set('q', cat.q.trim());
  if (cat.category) params.set('category', cat.category);

  try {
    const res = await api(`/api/catalog?${params.toString()}`);
    if (reqId !== cat.requestId) return;
    cat.page = res.page;
    cat.total = res.total;
    cat.totalPages = res.total_pages;
    cat.facets = res.categories || [];
    cat.kindCounts = res.kind_counts || { texture: 0, model: 0 };
    cat.fetchedAt = res.fetched_at;
    cat.stale = res.stale;
    cat.warning = res.warning || null;
    cat.error = null;
    cat.loading = false;
    cat.loadingMore = false;
    cat.loadedOnce = true;
    if (reset) {
      cat.items = res.items || [];
    } else {
      const seen = new Set(cat.items.map((a) => `${a.provider}:${a.kind}:${a.id}`));
      const next = (res.items || []).filter((a) => !seen.has(`${a.provider}:${a.kind}:${a.id}`));
      cat.items = cat.items.concat(next);
    }
  } catch (err) {
    if (reqId !== cat.requestId) return;
    cat.loading = false;
    cat.loadingMore = false;
    cat.error = err?.message || '加载资源目录失败';
  }

  if (ctx.state.page === 'discover') {
    syncCatalogControls(ctx);
    renderCatalogBody(ctx);
  }
}

function syncCatalogControls(ctx) {
  const cat = ctx.state.catalog;
  const provider = currentProvider(ctx);
  const searchInput = document.getElementById('global-search');
  if (searchInput && document.activeElement !== searchInput) {
    searchInput.value = cat.q;
  }
  if (searchInput) {
    searchInput.placeholder = `在 ${provider.name} 中搜索${provider.kinds.includes('texture') ? '贴图' : ''}${provider.kinds.length > 1 ? '与' : ''}${provider.kinds.includes('model') ? '模型' : ''}，例如 concrete / chair / rock…`;
  }
  document.getElementById('search-clear')?.classList.toggle('visible', Boolean(cat.q));
  const sortSelect = document.getElementById('sort-select');
  if (sortSelect) sortSelect.value = cat.sort;

  renderSourceTabs(ctx);
  const kinds = provider.kinds || ['texture', 'model'];
  document.querySelectorAll('#kind-tabs .kind-tab').forEach((btn) => {
    const kind = btn.dataset.kind;
    const supported = kind === 'all' || kinds.includes(kind);
    btn.hidden = !supported;
    btn.disabled = !supported;
    btn.classList.toggle('active', kind === cat.kind);
  });
}

function renderCatalogBody(ctx) {
  if (ctx.state.page !== 'discover') return;
  const cat = ctx.state.catalog;
  const grid = document.getElementById('catalog-grid');
  if (!grid) return;
  const provider = currentProvider(ctx);
  const meta = providerMeta(provider);

  // Hero copy tailored to the selected provider
  const kicker = document.getElementById('hero-kicker');
  if (kicker) kicker.innerHTML = `<span class="signal-dot"></span> ${esc(meta.kicker)}`;
  const heroTitle = document.getElementById('hero-title');
  if (heroTitle) {
    const providerTitles = {
      polypizza: ['把低模资产，', '锻造成你的本地素材库。'],
      sketchfab: ['把社区 3D 模型，', '锻造成你的本地素材库。'],
      cgbookcase: ['把 CC0 PBR 贴图，', '锻造成你的本地素材库。'],
      texturecan: ['把免费 PBR 材质，', '锻造成你的本地素材库。'],
      sharetextures: ['把免费材质与模型，', '锻造成你的本地素材库。'],
      kenney: ['把游戏就绪模型，', '锻造成你的本地素材库。'],
      smithsonian: ['把博物馆级藏品，', '锻造成你的本地素材库。'],
    };
    const lines = providerTitles[cat.provider] || ['把开放版权资产，', '锻造成你的本地素材库。'];
    heroTitle.innerHTML = `${esc(lines[0])}<br><em>${esc(lines[1])}</em>`;
  }
  const desc = document.getElementById('hero-desc');
  if (desc) desc.textContent = provider.description || '';
  const totalLabel = document.getElementById('hero-total-label');
  if (totalLabel) totalLabel.textContent = meta.totalLabel;
  const statEl = document.getElementById('hero-format-stat');
  if (statEl) statEl.textContent = meta.stat;
  const statLabel = document.getElementById('hero-format-label');
  if (statLabel) statLabel.textContent = meta.statLabel;

  // Kind tab counts
  const kc = cat.kindCounts || { texture: 0, model: 0 };
  const totalKinds = (kc.texture || 0) + (kc.model || 0);
  const countNodes = document.querySelectorAll('#kind-tabs [data-count]');
  countNodes.forEach((node) => {
    const key = node.dataset.count;
    const value = key === 'all' ? totalKinds : kc[key] || 0;
    node.textContent = value ? formatInt(value) : '—';
  });

  // Hero numbers
  const isDefaultSource = cat.provider === 'polyhaven';
  const heroTex = kc.texture || 0;
  const heroMod = kc.model || 0;
  const setText = (id, text) => {
    const el = document.getElementById(id);
    if (el) el.textContent = text;
  };
  setText('hero-tex-count', heroTex ? formatInt(heroTex) : (isDefaultSource && cat.loadedOnce ? '0' : '—'));
  setText('hero-mod-count', heroMod ? formatInt(heroMod) : (isDefaultSource && cat.loadedOnce ? '0' : '—'));
  setText('hero-total-count', heroTex + heroMod ? formatInt(heroTex + heroMod) : (cat.loadedOnce && !cat.error ? '0' : '—'));

  // Category chips
  const catRow = document.getElementById('category-row');
  if (catRow) {
    const facets = cat.facets || [];
    const hasSelected = !cat.category || facets.some((f) => f.name === cat.category);
    const chips = [
      `<button class="cat-chip ${cat.category === '' ? 'active' : ''}" data-category="" type="button">全部类型</button>`,
      ...facets.map((f) => {
        const active = cat.category === f.name;
        return `<button class="cat-chip ${active ? 'active' : ''}" data-category="${esc(f.name)}" type="button" title="${esc(f.name)}">${esc(categoryLabel(f.name))}<em>${f.count}</em></button>`;
      }),
    ];
    if (!hasSelected) {
      chips.push(
        `<button class="cat-chip active" data-category="${esc(cat.category)}" type="button" title="${esc(cat.category)}">${esc(categoryLabel(cat.category))}</button>`,
      );
    }
    catRow.innerHTML = chips.join('');
  }

  // Result line + cache info
  const resultCount = document.getElementById('result-count');
  if (resultCount) {
    if (cat.loading) {
      resultCount.textContent = `正在检索 ${provider.name} 目录…`;
    } else if (cat.error) {
      resultCount.textContent = '目录加载失败';
    } else {
      const pieces = [`共 <strong>${formatInt(cat.total)}</strong> 项资源`];
      if (cat.q.trim()) pieces.push(`关键词 “${esc(cat.q.trim())}”`);
      if (cat.category) pieces.push(`分类 ${esc(categoryLabel(cat.category))}`);
      if (cat.items.length > 0 && cat.items.length < cat.total) {
        pieces.push(`已显示 ${formatInt(cat.items.length)} 项`);
      }
      resultCount.innerHTML = pieces.join('<span class="sep">·</span>');
    }
  }
  const cacheInfo = document.getElementById('cache-info');
  if (cacheInfo) {
    if (cat.fetchedAt) {
      cacheInfo.innerHTML = `<span class="cache-dot ${cat.stale ? 'stale' : ''}"></span>${cat.stale ? '离线缓存' : '目录缓存'} · ${esc(timeAgo(cat.fetchedAt))}更新`;
      cacheInfo.title = cat.warning || '';
    } else {
      cacheInfo.textContent = '';
    }
  }

  const warningEl = document.getElementById('catalog-warning');
  if (warningEl) {
    if (cat.warning && cat.items.length > 0) {
      warningEl.hidden = false;
      warningEl.innerHTML = `${icon('alert', 15)}<span>${esc(cat.warning)}</span><button class="link-btn" id="catalog-warning-retry" type="button">重试刷新</button>`;
    } else {
      warningEl.hidden = true;
      warningEl.innerHTML = '';
    }
  }

  const authNote = document.getElementById('source-auth-note');
  if (authNote) {
    if (providerAuthMissing(provider) && provider.auth_note) {
      authNote.hidden = false;
      authNote.innerHTML = `${icon('key', 15)}<span>${esc(provider.auth_note)}</span><button class="link-btn" data-auth-settings type="button">前往设置</button>`;
    } else {
      authNote.hidden = true;
      authNote.innerHTML = '';
    }
  }

  // Grid
  if (cat.loading && cat.items.length === 0) {
    grid.innerHTML = Array.from({ length: 12 }, () => `
      <div class="asset-card skeleton-card" aria-hidden="true">
        <div class="skeleton skeleton-media"></div>
        <div class="card-body">
          <div class="skeleton skeleton-line w-70"></div>
          <div class="skeleton skeleton-line w-45"></div>
          <div class="skeleton skeleton-line w-55 short"></div>
        </div>
      </div>`).join('');
  } else if (cat.error && cat.items.length === 0) {
    const needAuth = providerAuthMissing(provider);
    grid.innerHTML = `
      <div class="state-box grid-empty error-state">
        <div class="state-icon">${icon(needAuth ? 'key' : 'alert', 28)}</div>
        <h3>${needAuth ? `需要配置 ${esc(provider.name)} 凭证` : '无法加载资源目录'}</h3>
        <p>${esc(cat.error)}</p>
        <div class="state-actions">
          ${needAuth ? `<button class="btn primary" id="catalog-open-settings" type="button">${icon('key', 15)} 前往设置填写</button>` : ''}
          <button class="btn ghost" id="catalog-retry" type="button">${icon('refresh', 15)} 重新加载</button>
        </div>
      </div>`;
  } else if (!cat.loading && cat.items.length === 0) {
    grid.innerHTML = `
      <div class="state-box grid-empty">
        <div class="state-icon">${icon('search', 28)}</div>
        <h3>没有找到匹配的资产</h3>
        <p>试试更换关键词，或者清空类型与分类筛选后重新浏览。</p>
        <button class="btn ghost" id="clear-filter-btn" type="button">${icon('refresh', 15)} 清空全部筛选</button>
      </div>`;
  } else {
    const localIndex = ctx.state.localIndex || new Map();
    grid.innerHTML = cat.items.map((asset) => assetCardHtml(asset, localIndex)).join('');
  }

  // Load more button
  const more = document.getElementById('load-more');
  if (more) {
    const remaining = Math.max(0, cat.total - cat.items.length);
    const show = !cat.loading && !cat.error && cat.items.length > 0 && remaining > 0;
    more.hidden = !show;
    more.disabled = cat.loadingMore;
    more.innerHTML = cat.loadingMore
      ? `<span class="btn-spinner"></span> 正在加载…`
      : `加载更多 <span class="more-count">还有 ${formatInt(remaining)} 项</span>`;
  }
}

function assetCardHtml(asset, localIndex) {
  const locals = localIndex.get(assetKey(asset)) || [];
  const localFlag = locals.length
    ? `<span class="local-flag">${icon('check', 12)} 本地已有</span>`
    : '';
  const maxRes = asset.max_resolution?.[0]
    ? `${Math.round(asset.max_resolution[0] / 1024)}K`
    : '';
  const metaRight = asset.kind === 'model'
    ? (asset.polycount ? `${formatNumber(asset.polycount)} 面` : '')
    : (maxRes ? `最高 ${maxRes}` : '');
  const author = asset.authors?.[0] ? `by ${asset.authors[0]}` : '';
  const popularity = asset.likes != null
    ? `<span class="card-downloads" title="点赞数">${icon('heart', 13)} ${formatNumber(asset.likes)}</span>`
    : (asset.downloads > 0
      ? `<span class="card-downloads" title="下载量">${icon('download', 13)} ${formatNumber(asset.downloads)}</span>`
      : `<span class="card-downloads" title="三角面数">${icon('cube', 13)} ${formatNumber(asset.polycount || 0)}</span>`);

  return `
  <article class="asset-card" data-id="${esc(asset.id)}" data-kind="${esc(asset.kind)}" tabindex="0" role="button" aria-label="${esc(asset.name)}，${kindLabel(asset.kind)}">
    <div class="card-media">
      <img src="${esc(thumbnailUrl(asset))}" alt="${esc(asset.name)}" loading="lazy" decoding="async">
      <div class="card-flags">
        <span class="kind-tag ${asset.kind === 'model' ? 'model' : 'texture'}">${asset.kind === 'model' ? icon('cube', 12) : icon('texture', 12)} ${kindLabel(asset.kind)}</span>
        ${localFlag}
      </div>
      ${maxRes ? `<span class="res-flag">${esc(maxRes)}</span>` : ''}
      <span class="card-quick">配置下载 ${icon('arrowRight', 14)}</span>
    </div>
    <div class="card-body">
      <h3 class="card-title" title="${esc(asset.name)}">${esc(asset.name)}</h3>
      <div class="card-sub">${esc(categorySubtitle(asset.categories))}</div>
      <div class="card-meta">
        ${popularity}
        <span class="card-author" title="${esc((asset.authors || []).join(', '))}">${esc(author)}</span>
        <span class="card-res">${esc(metaRight)}</span>
      </div>
    </div>
  </article>`;
}

/* ------------------------------------------------------------------ */
/* Asset detail drawer + download configuration                        */
/* ------------------------------------------------------------------ */

function getLocals(ctx, asset) {
  return ctx.state.localIndex?.get(assetKey(asset)) || [];
}

function dimensionText(asset) {
  const dims = asset.dimensions || [];
  if (!dims.length) return '—';
  const fmt = (v) => {
    const meters = v / 1000;
    return meters >= 10 ? meters.toFixed(1) : meters >= 1 ? meters.toFixed(2) : meters.toFixed(3);
  };
  const shown = dims.slice(0, 3).map(fmt).join(' × ');
  return `${shown} m`;
}

function maxResText(asset) {
  const max = asset.max_resolution?.[0];
  if (!max) return '—';
  return `${Math.round(max / 1024)}K（${formatInt(max)} px）`;
}

function drawerHtml(col) {
  const asset = col.asset;
  const locals = getLocals({ state: col.ctxState }, asset);
  const localPill = locals.length
    ? `<span class="local-pill">${icon('check', 12)} 本地已有 ${locals.slice(0, 2).map((l) => `${formatResolutionLabel(l.resolution)}·${l.format.toUpperCase()}`).join(' / ')}${locals.length > 2 ? ` +${locals.length - 2}` : ''}</span>`
    : '';
  const shortLicense = (() => {
    const lic = assetLicense(asset, col.ctxState);
    return /cc0/i.test(lic) ? 'CC0 · 可商用' : lic;
  })();
  const info = (col.ctxState?.providersData?.active || []).find((p) => p.id === asset.provider);
  const providerName = info?.name || asset.provider;
  const authors = asset.authors?.length ? asset.authors.join('、') : '—';
  const tags = (asset.tags || []).slice(0, 10);
  const categories = (asset.categories || []).slice(0, 8);
  const description = asset.description
    || asset.attributes?.attribution
    || '该来源暂未提供文字描述。';

  let metaCells;
  if (asset.provider === 'sketchfab') {
    metaCells = [
      ['作者', authors],
      ['许可', assetLicense(asset, col.ctxState)],
      ['点赞 / 浏览', `${asset.likes != null ? formatNumber(asset.likes) : '—'} / ${asset.views != null ? formatNumber(asset.views) : '—'}`],
      ['面数', asset.polycount ? `${formatInt(asset.polycount)} 三角面` : '—'],
    ];
  } else if (asset.provider === 'polypizza') {
    metaCells = [
      ['作者', authors],
      ['许可', assetLicense(asset, col.ctxState)],
      ['分类', asset.categories?.length ? categoryLabel(asset.categories[0]) : '—'],
      ['面数', asset.polycount ? `${formatInt(asset.polycount)} 三角面` : '—'],
    ];
  } else if (asset.kind === 'model') {
    metaCells = [
      ['作者', authors],
      ['下载量', `${formatNumber(asset.downloads)} 次`],
      ['物理尺寸', dimensionText(asset)],
      ['面数', asset.polycount ? `${formatInt(asset.polycount)} 三角面` : '—'],
    ];
  } else {
    metaCells = [
      ['作者', authors],
      ['下载量', `${formatNumber(asset.downloads)} 次`],
      ['物理尺寸', dimensionText(asset)],
      ['最高分辨率', maxResText(asset)],
    ];
  }

  return `
    <div class="drawer-scroll">
      <div class="drawer-media">
        <img src="${esc(thumbnailUrl(asset))}" alt="${esc(asset.name)}">
        <div class="drawer-media-shade"></div>
        <span class="drawer-media-kind">${asset.kind === 'model' ? '3D MODEL' : 'PBR TEXTURE'}</span>
      </div>
      <div class="drawer-body">
        <button class="drawer-close" data-action="close-drawer" type="button" aria-label="关闭详情">${icon('close', 18)}</button>
        <div class="drawer-kicker">${esc(providerName.toUpperCase())} · ${asset.kind === 'model' ? '3D 模型' : 'PBR 贴图'}</div>
        <div class="drawer-title-row">
          <h2>${esc(asset.name)}</h2>
          ${localPill}
        </div>
        <p class="drawer-desc">${esc(description)}</p>

        <div class="meta-grid">
          ${metaCells.map(([label, value]) => `<div class="meta-cell"><span>${esc(label)}</span><strong title="${esc(value)}">${esc(value)}</strong></div>`).join('')}
        </div>

        <div class="tag-row">
          ${categories.map((c) => `<span class="tag-chip category">${esc(categoryLabel(c))}</span>`).join('')}
          ${tags.map((t) => `<span class="tag-chip">${esc(t.replace(/_/g, ' '))}</span>`).join('')}
        </div>

        <div class="download-panel">
          <div class="panel-head">
            <div>
              <div class="panel-kicker">DOWNLOAD CONFIG</div>
              <h3>配置下载</h3>
            </div>
            <span class="panel-caption" title="${esc(assetLicense(asset, col.ctxState))}">${esc(shortLicense)}</span>
          </div>
          ${downloadPanelBody(col)}
        </div>
      </div>
    </div>`;
}

function downloadPanelBody(col) {
  if (col.loading) {
    return `
      <div class="panel-loading">
        <div class="skeleton skeleton-line w-35"></div>
        <div class="seg-skeleton">${'<span class="skeleton"></span>'.repeat(4)}</div>
        <div class="skeleton skeleton-line w-30"></div>
        <div class="map-grid">${'<div class="skeleton skeleton-map"></div>'.repeat(4)}</div>
        <div class="panel-loading-text"><span class="btn-spinner"></span> 正在读取分辨率、格式与文件大小…</div>
      </div>`;
  }
  if (col.error) {
    return `
      <div class="panel-error">
        ${icon('alert', 20)}
        <div>
          <strong>无法读取文件清单</strong>
          <p>${esc(col.error)}</p>
          <button class="btn ghost small" data-action="retry-files" type="button">${icon('refresh', 14)} 重新加载</button>
        </div>
      </div>`;
  }

  const asset = col.asset;
  const resolutions = col.catalog?.resolutions || [];
  const res = currentResolution(col);
  if (!res) {
    return `<div class="panel-error">${icon('alert', 20)}<div><strong>没有可用的下载配置</strong><p>该来源未返回任何分辨率。</p></div></div>`;
  }
  const est = computeEstimate(col);
  const exactLocal = (col.ctxState?.localIndex?.get(assetKey(asset)) || [])
    .some((l) => l.resolution === col.resolution && l.format === col.format);

  const provider = (col.ctxState?.providersData?.active || []).find((p) => p.id === asset.provider)
    || currentProvider({ state: col.ctxState });
  const needAuth = providerAuthMissing(provider);

  let configFields = '';
  if (asset.kind === 'texture') {
    configFields += `
      <div class="field">
        <div class="field-label">文件格式</div>
        <div class="seg">
          ${(col.formatOptions || []).map((f) => `
            <button type="button" class="seg-btn ${col.format === f.id ? 'active' : ''}" data-action="set-format" data-value="${esc(f.id)}">${esc(f.label || f.id.toUpperCase())}</button>`).join('')}
        </div>
      </div>
      <div class="field">
        <div class="field-label-row">
          <span class="field-label">贴图通道 <em>${col.maps.size} / ${res.groups.filter((g) => g.formats.some((f) => f.id === col.format)).length}</em></span>
          <div class="field-quick">
            <button type="button" class="link-btn" data-action="maps-recommended">推荐组合</button>
            <button type="button" class="link-btn" data-action="maps-all">全选</button>
          </div>
        </div>
        <div class="map-grid ${res.groups.length === 1 ? 'single' : ''}">
          ${res.groups.map((g) => {
            const opt = g.formats.find((f) => f.id === col.format);
            const supported = Boolean(opt);
            const checked = supported && col.maps.has(g.id);
            return `
              <label class="map-item ${checked ? 'selected' : ''} ${supported ? '' : 'disabled'}">
                <input type="checkbox" data-map="${esc(g.id)}" ${checked ? 'checked' : ''} ${supported ? '' : 'disabled'}>
                <span class="map-check">${icon('check', 12)}</span>
                <span class="map-info">
                  <strong>${esc(g.label)}${g.recommended ? '<em class="rec-dot">推荐</em>' : ''}</strong>
                  <small>${supported ? formatBytes(opt.size) : `${esc((col.format || '').toUpperCase())} 不可用`}</small>
                </span>
              </label>`;
          }).join('')}
        </div>
      </div>`;
  } else {
    const sketchfabHint = col.format === 'usdz'
      ? 'USDZ 压缩包下载后自动解压并归档到本地库'
      : 'glTF ZIP 下载后自动解压并实时预览';
    let modelHint = 'glTF 可直接在本地库中实时预览';
    if (asset.provider === 'ambientcg') {
      modelHint = 'ZIP 下载后自动解压，OBJ/MTL 与贴图可在本地库中预览';
    } else if (asset.provider === 'polypizza') {
      modelHint = 'GLB 单文件可直接在本地库中实时预览';
    } else if (asset.provider === 'sketchfab') {
      modelHint = sketchfabHint;
    } else if (asset.provider === 'kenney') {
      modelHint = 'ZIP 内含 GLB / OBJ / FBX 与贴图，下载后自动解压并优先用 GLB 实时预览';
    } else if (asset.provider === 'smithsonian') {
      modelHint = col.format === 'glb'
        ? 'GLB 单文件可直接在本地库中实时预览'
        : (col.format === 'usdz' ? 'USDZ 单文件直接归档，可在系统 AR 查看器打开' : 'ZIP 下载后自动解压，glTF / OBJ 可在本地库中实时预览');
    } else if (asset.provider === 'sharetextures') {
      modelHint = res.id === 'source'
        ? 'Blender / FBX 源文件直接用 DCC 软件打开（浏览器暂不支持实时预览）'
        : '1K–4K 贴图包（ZIP）下载后自动解压并按通道归档';
    }
          configFields += `
      <div class="field">
        <div class="field-label-row">
          <span class="field-label">模型格式</span>
          <div class="field-quick"><span class="field-hint">${esc(modelHint)}</span></div>
        </div>
        <div class="map-grid ${res.groups.length === 1 ? 'single' : ''}">
          ${res.groups.map((g) => {
            const opt = g.formats[0];
            const checked = col.format === g.id;
            return `
              <label class="map-item ${checked ? 'selected' : ''}">
                <input type="radio" name="model-format" value="${esc(g.id)}" ${checked ? 'checked' : ''}>
                <span class="map-check">${icon('check', 12)}</span>
                <span class="map-info">
                  <strong>${esc(g.label)}${g.recommended ? '<em class="rec-dot">推荐</em>' : ''}</strong>
                  <small>${opt ? `${opt.file_count} 个文件 · ${sizeLabel(opt.size)}` : '暂无文件'}</small>
                </span>
              </label>`;
          }).join('')}
        </div>
      </div>`;
  }

  const submitLabel = col.submitting
    ? '<span class="btn-spinner"></span> 正在加入队列…'
    : `下载到本地 · ${sizeLabel(est.size)} ${icon('arrowRight', 16)}`;

  let hint;
  if (col.submittedJobId) {
    hint = '任务已在后台运行。可在「下载任务」中查看进度，完成后自动登记到本地资产库。';
  } else if (exactLocal) {
    hint = `本地已有 ${formatResolutionLabel(col.resolution)} ${(col.format || '').toUpperCase()} 版本；再次下载完成后会校验并原子替换旧文件。`;
  } else if (asset.provider === 'ambientcg') {
    hint = 'ambientCG 以 ZIP 包分发：下载完成后自动解压并按贴图通道归档，原始工程文件一并保留。';
  } else if (asset.provider === 'sharetextures' && asset.kind === 'model' && col.resolution === 'source') {
    hint = 'ShareTextures 源模型为 FBX / Blender 原始文件直链，下载后直接归档，可用 DCC 软件打开。';
  } else if (['cgbookcase', 'texturecan', 'sharetextures'].includes(asset.provider)) {
    hint = `${provider.name} 以 ZIP 整包分发：下载完成后自动解压并按贴图通道归档，保留全部可用贴图与说明文件。`;
  } else {
    hint = '支持断点续传与 MD5 校验，完成后自动生成封面、元数据并登记到本地资产库。';
  }

  const destRel = `library/${asset.provider}/${asset.kind === 'texture' ? 'textures' : 'models'}/${asset.id}/${col.resolution}_${col.format}`;

  return `
    <div class="field">
      <div class="field-label">分辨率</div>
      <div class="seg">
        ${resolutions.map((r) => `
          <button type="button" class="seg-btn ${col.resolution === r.id ? 'active' : ''}" data-action="set-res" data-value="${esc(r.id)}">${esc(r.label || formatResolutionLabel(r.id))}</button>`).join('')}
      </div>
    </div>
    ${configFields}
    ${needAuth ? `<div class="panel-auth-warning">${icon('key', 15)}<span>${esc(provider.name)} 下载前需要配置凭证，当前尚未配置。</span><button class="link-btn" data-action="goto-settings" type="button">前往设置</button></div>` : ''}
    <div class="estimate-box">
      <div><span>预计下载</span><strong>${sizeLabel(est.size)}</strong></div>
      <div><span>文件数量</span><strong>${est.files} 个</strong></div>
      <div><span>保存规格</span><strong>${esc(formatResolutionLabel(col.resolution))} · ${esc((col.format || '').toUpperCase())}</strong></div>
    </div>
    ${col.submittedJobId
      ? `<button class="btn primary wide" data-action="goto-downloads" type="button">${icon('check', 17)} 已加入队列 · 查看下载任务 ${icon('arrowRight', 15)}</button>`
      : `<button class="btn primary wide" data-action="download-submit" type="button" ${col.submitting || est.count === 0 ? 'disabled' : ''}>${submitLabel}</button>`}
    <p class="hint">${esc(hint)}</p>
    <p class="hint path-hint">保存位置：<code>${esc(destRel)}</code></p>`;
}

function sizeLabel(bytes) {
  const value = Number(bytes) || 0;
  return value > 0 ? formatBytes(value) : '大小未知';
}

function currentResolution(col) {
  return (col.catalog?.resolutions || []).find((r) => r.id === col.resolution) || null;
}

function getFormatOptions(groups) {
  const order = ['jpg', 'png', 'exr', 'tif', 'tiff', 'hdr'];
  const found = new Map();
  for (const g of groups) {
    for (const f of g.formats || []) {
      if (!found.has(f.id)) found.set(f.id, f.label || f.id.toUpperCase());
    }
  }
  const rank = (id) => {
    const i = order.indexOf(id);
    return i === -1 ? 99 : i;
  };
  return [...found.entries()]
    .sort((a, b) => rank(a[0]) - rank(b[0]) || a[0].localeCompare(b[0]))
    .map(([id, label]) => ({ id, label }));
}

function applyResolution(col, { resetMaps = false } = {}) {
  const res = currentResolution(col);
  if (!res) return;
  if (col.asset.kind === 'model') {
    const valid = res.groups.find((g) => g.id === col.format && g.formats.length > 0);
    if (!valid) {
      const preferred = res.groups.find((g) => g.recommended && g.formats.length > 0) || res.groups.find((g) => g.formats.length > 0);
      col.format = preferred ? preferred.id : null;
    }
    col.maps = new Set();
    col.formatOptions = [];
    return;
  }

  col.formatOptions = getFormatOptions(res.groups);
  if (!col.formatOptions.some((f) => f.id === col.format)) {
    col.format = col.formatOptions.some((f) => f.id === 'jpg')
      ? 'jpg'
      : (col.formatOptions[0]?.id || null);
  }
  const supported = res.groups.filter((g) => g.formats.some((f) => f.id === col.format));
  const supportedIds = new Set(supported.map((g) => g.id));
  if (resetMaps) {
    // Default download config checks every channel supported by the chosen format.
    col.maps = new Set(supportedIds);
  } else {
    col.maps = new Set([...col.maps].filter((id) => supportedIds.has(id)));
  }
  if (col.maps.size === 0) {
    col.maps = new Set(supportedIds);
  }
}

function initDrawerSelection(col) {
  const resList = col.catalog?.resolutions || [];
  if (!resList.length) {
    col.resolution = null;
    col.format = null;
    col.maps = new Set();
    return;
  }
  // Defaults: 4K, PNG, all channels checked (fall back gracefully when unavailable).
  // 模型默认优先源文件，但 Smithsonian 的 source 是数百 MB 的完整精度扫描件，默认选 standard GLB。
  const preferSource = col.asset.kind === 'model' && col.asset.provider !== 'smithsonian';
  const preferred = (preferSource ? resList.find((r) => r.id === 'source') : null)
    || (col.asset.provider === 'smithsonian' ? resList.find((r) => r.id === 'standard') : null)
    || resList.find((r) => r.id === '4k')
    || resList.find((r) => r.id === '2k')
    || resList.find((r) => r.id === '1k')
    || resList[0];
  col.resolution = preferred.id;
  col.format = 'png';
  col.maps = new Set();
  applyResolution(col, { resetMaps: true });
}

function computeEstimate(col) {
  const res = currentResolution(col);
  if (!res) return { size: 0, files: 0, count: 0 };
  if (col.asset.kind === 'model') {
    const g = res.groups.find((x) => x.id === col.format);
    const opt = g?.formats[0];
    return { size: opt?.size || 0, files: opt?.file_count || 0, count: g ? 1 : 0 };
  }
  let size = 0;
  let files = 0;
  let count = 0;
  for (const g of res.groups) {
    if (!col.maps.has(g.id)) continue;
    const opt = g.formats.find((f) => f.id === col.format);
    if (!opt) continue;
    size += opt.size || 0;
    files += opt.file_count || 0;
    count += 1;
  }
  return { size, files, count };
}

async function loadDrawerCatalog(col, ctx) {
  col.loading = true;
  col.error = '';
  ctx.setDrawerContent(drawerHtml(col));
  const seq = col.requestSeq;
  try {
    const catalog = await api(assetFilesUrl(col.asset.provider, col.asset.id, col.asset.kind));
    if (seq !== col.requestSeq || ctx.state.assetDrawer !== col) return;
    col.catalog = catalog;
    col.loading = false;
    col.error = '';
    initDrawerSelection(col);
  } catch (err) {
    if (seq !== col.requestSeq || ctx.state.assetDrawer !== col) return;
    col.loading = false;
    col.error = err?.message || '读取文件清单失败';
  }
  if (ctx.state.assetDrawer === col) ctx.setDrawerContent(drawerHtml(col));
}

export function openAssetDrawer(asset, ctx) {
  const col = {
    asset,
    ctxState: ctx.state,
    catalog: null,
    loading: true,
    error: '',
    resolution: null,
    format: null,
    formatOptions: [],
    maps: new Set(),
    submitting: false,
    submittedJobId: null,
    requestSeq: ++drawerSeq,
  };
  ctx.state.assetDrawer = col;
  ctx.openDrawer(drawerHtml(col), {
    onClose: () => {
      col.requestSeq += 1;
      if (ctx.state.assetDrawer === col) ctx.state.assetDrawer = null;
    },
  });

  const aside = document.querySelector('#drawer-root .drawer');
  if (!aside) return;

  aside.addEventListener('click', (event) => {
    const actionEl = event.target.closest('[data-action]');
    if (!actionEl) return;
    const action = actionEl.dataset.action;
    if (action === 'close-drawer') {
      ctx.closeDrawer();
      return;
    }
    if (action === 'retry-files') {
      loadDrawerCatalog(col, ctx);
      return;
    }
    if (action === 'goto-downloads') {
      ctx.closeDrawer();
      ctx.navigate('downloads');
      return;
    }
    if (action === 'goto-settings') {
      ctx.closeDrawer();
      ctx.navigate('settings');
      return;
    }
    if (action === 'download-submit') {
      submitDrawerDownload(col, ctx);
      return;
    }
    if (col.loading || !col.catalog) return;

    if (action === 'set-res') {
      const value = actionEl.dataset.value;
      if (col.resolution === value) return;
      col.resolution = value;
      applyResolution(col, { resetMaps: true });
      ctx.setDrawerContent(drawerHtml(col));
    } else if (action === 'set-format') {
      const value = actionEl.dataset.value;
      if (col.format === value) return;
      col.format = value;
      applyResolution(col, { resetMaps: false });
      ctx.setDrawerContent(drawerHtml(col));
    } else if (action === 'maps-recommended') {
      const res = currentResolution(col);
      const supported = (res?.groups || []).filter((g) => g.formats.some((f) => f.id === col.format));
      const rec = supported.filter((g) => g.recommended).map((g) => g.id);
      col.maps = new Set(rec.length ? rec : supported.map((g) => g.id));
      ctx.setDrawerContent(drawerHtml(col));
    } else if (action === 'maps-all') {
      const res = currentResolution(col);
      const supported = (res?.groups || []).filter((g) => g.formats.some((f) => f.id === col.format));
      col.maps = new Set(supported.map((g) => g.id));
      ctx.setDrawerContent(drawerHtml(col));
    }
  });

  aside.addEventListener('change', (event) => {
    if (col.loading || !col.catalog) return;
    const mapInput = event.target.closest('input[data-map]');
    if (mapInput) {
      const id = mapInput.dataset.map;
      if (mapInput.checked) col.maps.add(id);
      else col.maps.delete(id);
      ctx.setDrawerContent(drawerHtml(col));
      return;
    }
    const formatInput = event.target.closest('input[name="model-format"]');
    if (formatInput) {
      col.format = formatInput.value;
      ctx.setDrawerContent(drawerHtml(col));
    }
  });

  loadDrawerCatalog(col, ctx);
}

async function submitDrawerDownload(col, ctx) {
  if (col.submitting || col.submittedJobId) return;
  const est = computeEstimate(col);
  if (est.count === 0) {
    toast('请至少选择一个要下载的内容', 'error');
    return;
  }
  col.submitting = true;
  ctx.setDrawerContent(drawerHtml(col));

  const payload = {
    provider: col.asset.provider,
    asset_id: col.asset.id,
    resolution: col.resolution,
    format: col.format,
    groups: col.asset.kind === 'texture' ? [...col.maps] : [col.format],
  };

  try {
    const job = await api('/api/downloads', { method: 'POST', body: payload });
    col.submitting = false;
    col.submittedJobId = job.id;
    if (ctx.state.assetDrawer === col) ctx.setDrawerContent(drawerHtml(col));
    // ctx.onJobCreated owns the "已加入下载队列" toast so it is shown exactly once.
    ctx.onJobCreated?.(job);
  } catch (err) {
    col.submitting = false;
    if (ctx.state.assetDrawer === col) ctx.setDrawerContent(drawerHtml(col));
    toast(err?.message || '加入下载队列失败', 'error');
  }
}