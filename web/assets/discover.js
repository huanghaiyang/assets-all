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
      <div class="hero-kicker"><span class="signal-dot"></span> POLY HAVEN · CC0 OPEN ASSET LIBRARY</div>
      <h1>把开放版权资产，<br><em>锻造成你的本地素材库。</em></h1>
      <p>检索 Poly Haven 的 PBR 贴图与 3D 模型，按分辨率、格式与通道精确抓取。断点续传、MD5 校验、实时 PBR 预览，一次配置，直接落入本地资产库。</p>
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
        <div><strong id="hero-total-count">—</strong><span>CC0 资产</span></div>
        <div><strong>16K</strong><span>最高分辨率</span></div>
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
  try {
    await api('/api/cache/refresh', { method: 'POST' });
    await Promise.all([loadCatalog(ctx, { reset: true }), ctx.refreshOverview(false)]);
    if (ctx.state.catalog.error) {
      toast(ctx.state.catalog.error, 'error');
    } else {
      toast('Poly Haven 目录已刷新', 'success');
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
    cat.error = null;
    cat.loading = true;
    cat.loadingMore = false;
  } else {
    cat.loadingMore = true;
  }
  if (ctx.state.page === 'discover') renderCatalogBody(ctx);

  const pageToLoad = reset ? 1 : (cat.page || 1) + 1;
  const params = new URLSearchParams({
    provider: 'polyhaven',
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
      const seen = new Set(cat.items.map((a) => `${a.kind}:${a.id}`));
      const next = (res.items || []).filter((a) => !seen.has(`${a.kind}:${a.id}`));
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
  const searchInput = document.getElementById('global-search');
  if (searchInput && document.activeElement !== searchInput) {
    searchInput.value = cat.q;
  }
  document.getElementById('search-clear')?.classList.toggle('visible', Boolean(cat.q));
  const sortSelect = document.getElementById('sort-select');
  if (sortSelect) sortSelect.value = cat.sort;

  document.querySelectorAll('#kind-tabs .kind-tab').forEach((btn) => {
    btn.classList.toggle('active', btn.dataset.kind === cat.kind);
  });
}

function renderCatalogBody(ctx) {
  if (ctx.state.page !== 'discover') return;
  const cat = ctx.state.catalog;
  const grid = document.getElementById('catalog-grid');
  if (!grid) return;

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
  const ov = ctx.state.overview;
  const heroTex = kc.texture || ov?.catalog?.textures || 0;
  const heroMod = kc.model || ov?.catalog?.models || 0;
  const setText = (id, text) => {
    const el = document.getElementById(id);
    if (el) el.textContent = text;
  };
  setText('hero-tex-count', heroTex ? formatInt(heroTex) : '—');
  setText('hero-mod-count', heroMod ? formatInt(heroMod) : '—');
  setText('hero-total-count', heroTex + heroMod ? formatInt(heroTex + heroMod) : '—');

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
      resultCount.textContent = '正在检索 Poly Haven 目录…';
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
    grid.innerHTML = `
      <div class="state-box grid-empty error-state">
        <div class="state-icon">${icon('alert', 28)}</div>
        <h3>无法加载资源目录</h3>
        <p>${esc(cat.error)}</p>
        <button class="btn ghost" id="catalog-retry" type="button">${icon('refresh', 15)} 重新加载</button>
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

  return `
  <article class="asset-card" data-id="${esc(asset.id)}" data-kind="${esc(asset.kind)}" tabindex="0" role="button" aria-label="${esc(asset.name)}，${kindLabel(asset.kind)}">
    <div class="card-media">
      <img src="${esc(asset.thumbnail_url)}" alt="${esc(asset.name)}" loading="lazy" decoding="async">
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
        <span class="card-downloads">${icon('download', 13)} ${formatNumber(asset.downloads)}</span>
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
  const authors = asset.authors?.length ? asset.authors.join('、') : '—';
  const tags = (asset.tags || []).slice(0, 10);
  const categories = (asset.categories || []).slice(0, 8);

  const metaCells = asset.kind === 'model'
    ? [
        ['作者', authors],
        ['下载量', `${formatNumber(asset.downloads)} 次`],
        ['物理尺寸', dimensionText(asset)],
        ['面数', asset.polycount ? `${formatInt(asset.polycount)} 三角面` : '—'],
      ]
    : [
        ['作者', authors],
        ['下载量', `${formatNumber(asset.downloads)} 次`],
        ['物理尺寸', dimensionText(asset)],
        ['最高分辨率', maxResText(asset)],
      ];

  return `
    <div class="drawer-scroll">
      <div class="drawer-media">
        <img src="${esc(asset.thumbnail_url)}" alt="${esc(asset.name)}">
        <div class="drawer-media-shade"></div>
        <span class="drawer-media-kind">${asset.kind === 'model' ? '3D MODEL' : 'PBR TEXTURE'}</span>
      </div>
      <div class="drawer-body">
        <button class="drawer-close" data-action="close-drawer" type="button" aria-label="关闭详情">${icon('close', 18)}</button>
        <div class="drawer-kicker">${esc(asset.provider.toUpperCase())} · ${asset.kind === 'model' ? '3D 模型' : 'PBR 贴图'}</div>
        <div class="drawer-title-row">
          <h2>${esc(asset.name)}</h2>
          ${localPill}
        </div>
        <p class="drawer-desc">${esc(asset.description || '该来源暂未提供文字描述。')}</p>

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
            <span class="panel-caption">CC0 · 可商用</span>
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
        <div class="map-grid">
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
    configFields += `
      <div class="field">
        <div class="field-label-row">
          <span class="field-label">模型格式</span>
          <div class="field-quick"><span class="field-hint">glTF 可直接在本地库中实时预览</span></div>
        </div>
        <div class="map-grid">
          ${res.groups.map((g) => {
            const opt = g.formats[0];
            const checked = col.format === g.id;
            return `
              <label class="map-item ${checked ? 'selected' : ''}">
                <input type="radio" name="model-format" value="${esc(g.id)}" ${checked ? 'checked' : ''}>
                <span class="map-check">${icon('check', 12)}</span>
                <span class="map-info">
                  <strong>${esc(g.label)}${g.recommended ? '<em class="rec-dot">推荐</em>' : ''}</strong>
                  <small>${opt ? `${opt.file_count} 个文件 · ${formatBytes(opt.size)}` : '暂无文件'}</small>
                </span>
              </label>`;
          }).join('')}
        </div>
      </div>`;
  }

  const submitLabel = col.submitting
    ? '<span class="btn-spinner"></span> 正在加入队列…'
    : `下载到本地 · ${formatBytes(est.size)} ${icon('arrowRight', 16)}`;

  let hint;
  if (col.submittedJobId) {
    hint = '任务已在后台运行。可在「下载任务」中查看进度，完成后自动登记到本地资产库。';
  } else if (exactLocal) {
    hint = `本地已有 ${formatResolutionLabel(col.resolution)} ${(col.format || '').toUpperCase()} 版本；再次下载完成后会校验并原子替换旧文件。`;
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
    <div class="estimate-box">
      <div><span>预计下载</span><strong>${formatBytes(est.size)}</strong></div>
      <div><span>文件数量</span><strong>${est.files} 个</strong></div>
      <div><span>保存规格</span><strong>${esc(formatResolutionLabel(col.resolution))} · ${esc((col.format || '').toUpperCase())}</strong></div>
    </div>
    ${col.submittedJobId
      ? `<button class="btn primary wide" data-action="goto-downloads" type="button">${icon('check', 17)} 已加入队列 · 查看下载任务 ${icon('arrowRight', 15)}</button>`
      : `<button class="btn primary wide" data-action="download-submit" type="button" ${col.submitting || est.count === 0 ? 'disabled' : ''}>${submitLabel}</button>`}
    <p class="hint">${esc(hint)}</p>
    <p class="hint path-hint">保存位置：<code>${esc(destRel)}</code></p>`;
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
  const preferred = resList.find((r) => r.id === '4k')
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