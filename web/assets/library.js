import { api, libraryAssetUrl } from './api.js';
import {
  icon, esc, formatBytes, formatNumber, formatInt, formatDate, timeAgo, categoryLabel,
  categorySubtitle, kindLabel, formatResolutionLabel, extOf, toast, openModal,
  confirmDialog,
} from './ui.js';

const IMAGE_EXTS = new Set(['jpg', 'jpeg', 'png', 'webp']);

const MAP_LABELS = {
  diffuse: '漫反射 Diffuse',
  nor_gl: '法线 (OpenGL)',
  nor_dx: '法线 (DirectX)',
  rough: '粗糙度 Roughness',
  ao: '环境光遮蔽 AO',
  displacement: '置换 Displacement',
  metal: '金属度 Metalness',
  arm: 'ARM 打包贴图',
  package: '完整贴图包',
  source: '工程 / 源文件',
  preview: '预览图',
  emissive: '自发光 Emissive',
  alpha: '透明度 Alpha',
  spec: '高光 Specular',
  bump: '凹凸 Bump',
};

const MODEL_LABELS = {
  gltf: 'glTF 2.0',
  glb: 'glTF Binary',
  fbx: 'FBX',
  blend: 'Blender',
  usd: 'USD / USDZ',
  obj: 'Wavefront OBJ',
  mtl: 'MTL 材质',
};

const MODEL_PREVIEW_EXTS = ['gltf', 'glb', 'obj'];

let localDrawerSeq = 0;

const PAGE_HTML = `
<section class="library-page page-enter">
  <div class="page-head">
    <div>
      <div class="eyebrow">LOCAL LIBRARY</div>
      <h1>本地资产库</h1>
      <p>已归档到本机的 PBR 贴图与 3D 模型。点击卡片可实时预览材质球或 glTF / GLB / OBJ 模型、查看文件详情，并直接打开所在目录。</p>
    </div>
    <div class="page-actions">
      <button class="btn primary small" id="add-texture-btn" data-lib-action="add-texture" type="button">${icon('upload', 15)} 添加贴图</button>
      <button class="btn ghost small" id="verify-library-btn" data-lib-action="verify" type="button">${icon('shield', 15)} 校验文件</button>
      <a class="btn ghost small" id="export-library-btn" href="/api/library/export" download="polyforge-library-export.json">${icon('download', 15)} 导出清单</a>
      <button class="btn ghost small icon-btn-text" id="refresh-library-btn" data-lib-action="refresh" type="button" title="刷新本地库" aria-label="刷新本地库">${icon('refresh', 15)}</button>
    </div>
  </div>

  <div class="library-summary" id="library-summary"></div>

  <div class="library-toolbar">
    <div class="search-field">
      ${icon('search', 16)}
      <input id="library-search" class="input" type="search" placeholder="搜索本地资产、标签或作者…" autocomplete="off">
      <button id="library-search-clear" class="search-clear" type="button" aria-label="清空搜索">${icon('close', 14)}</button>
    </div>
    <div class="kind-tabs compact" id="lib-kind-tabs">
      <button class="kind-tab active" data-lib-kind="all" type="button">全部 <span data-lib-count="all">0</span></button>
      <button class="kind-tab" data-lib-kind="texture" type="button">贴图 <span data-lib-count="texture">0</span></button>
      <button class="kind-tab" data-lib-kind="model" type="button">模型 <span data-lib-count="model">0</span></button>
    </div>
    <label class="select-wrap" aria-label="排序方式">
      ${icon('settings', 15)}
      <select id="lib-sort" class="select">
        <option value="recent">最近下载</option>
        <option value="name">名称 A–Z</option>
        <option value="size">占用空间</option>
      </select>
    </label>
  </div>

  <div class="lib-grid" id="library-grid" aria-live="polite"></div>
</section>`;

export function renderLibrary(root, ctx) {
  const filter = ctx.state.libraryFilter;
  root.innerHTML = PAGE_HTML;

  const searchInput = document.getElementById('library-search');
  const clearBtn = document.getElementById('library-search-clear');
  searchInput.value = filter.q || '';
  clearBtn.classList.toggle('visible', Boolean(filter.q));
  document.getElementById('lib-sort').value = filter.sort || 'recent';

  searchInput.addEventListener('input', () => {
    filter.q = searchInput.value;
    clearBtn.classList.toggle('visible', Boolean(filter.q));
    updateLibraryView(ctx);
  });
  searchInput.addEventListener('keydown', (event) => {
    if (event.key === 'Escape') {
      searchInput.value = '';
      filter.q = '';
      clearBtn.classList.remove('visible');
      updateLibraryView(ctx);
      searchInput.blur();
    }
  });
  clearBtn.addEventListener('click', () => {
    filter.q = '';
    searchInput.value = '';
    clearBtn.classList.remove('visible');
    updateLibraryView(ctx);
    searchInput.focus();
  });
  document.getElementById('lib-sort').addEventListener('change', (event) => {
    filter.sort = event.target.value;
    updateLibraryView(ctx);
  });

  root.onclick = async (event) => {
    const action = event.target.closest('[data-lib-action]');
    if (action) {
      const type = action.dataset.libAction;
      if (type === 'refresh') {
        action.disabled = true;
        try {
          await Promise.all([ctx.reloadLibrary(), ctx.refreshOverview(false)]);
          updateLibraryView(ctx);
          toast('本地资产库已刷新', 'success');
        } catch (err) {
          toast(err?.message || '刷新失败', 'error');
        } finally {
          action.disabled = false;
        }
        return;
      }
      if (type === 'add-texture') {
        openImportTextureModal(ctx);
        return;
      }
      if (type === 'verify') {
        await verifyLibrary(ctx);
        return;
      }
      if (type === 'retry') {
        try {
          await ctx.reloadLibrary();
          updateLibraryView(ctx);
        } catch (err) {
          toast(err?.message || '加载失败', 'error');
        }
        return;
      }
      if (type === 'reset-filter') {
        ctx.state.libraryFilter = { q: '', kind: 'all', sort: 'recent' };
        const input = document.getElementById('library-search');
        if (input) input.value = '';
        const sort = document.getElementById('lib-sort');
        if (sort) sort.value = 'recent';
        clearBtn.classList.remove('visible');
        updateLibraryView(ctx);
        return;
      }
      if (type === 'go-discover') {
        ctx.navigate('discover');
        return;
      }
    }

    const kindBtn = event.target.closest('[data-lib-kind]');
    if (kindBtn) {
      ctx.state.libraryFilter.kind = kindBtn.dataset.libKind;
      updateLibraryView(ctx);
      return;
    }

    const card = event.target.closest('.local-card');
    if (card) {
      openLocalDrawer(card.dataset.localId, ctx);
    }
  };

  root.onkeydown = (event) => {
    if (event.key !== 'Enter' && event.key !== ' ') return;
    const card = event.target.closest('.local-card');
    if (!card) return;
    event.preventDefault();
    card.click();
  };

  updateLibraryView(ctx);

  // Refresh in the background when entering the page; the current list stays interactive.
  ctx.reloadLibrary()
    .then(() => {
      if (ctx.state.page === 'library') updateLibraryView(ctx);
    })
    .catch((err) => {
      ctx.state.libraryError = err?.message || '加载本地资产库失败';
      if (ctx.state.page === 'library') updateLibraryView(ctx);
    });
}

export function updateLibraryView(ctx) {
  if (ctx.state.page !== 'library') return;
  const grid = document.getElementById('library-grid');
  const summaryEl = document.getElementById('library-summary');
  if (!grid || !summaryEl) return;

  const all = ctx.state.library || [];
  const filter = ctx.state.libraryFilter;
  const texCount = all.filter((a) => a.kind === 'texture').length;
  const modCount = all.filter((a) => a.kind === 'model').length;
  const totalBytes = all.reduce((sum, a) => sum + (a.size_bytes || 0), 0);

  summaryEl.innerHTML = `
    <div class="library-stat"><span>资产总数</span><strong>${formatInt(all.length)}</strong><em>项</em></div>
    <div class="library-stat"><span>占用空间</span><strong>${formatBytes(totalBytes)}</strong></div>
    <div class="library-stat"><span>PBR 贴图</span><strong>${formatInt(texCount)}</strong><em>项</em></div>
    <div class="library-stat"><span>3D 模型</span><strong>${formatInt(modCount)}</strong><em>项</em></div>
  `;

  document.querySelectorAll('#lib-kind-tabs [data-lib-kind]').forEach((btn) => {
    const kind = btn.dataset.libKind;
    btn.classList.toggle('active', filter.kind === kind);
    const badge = btn.querySelector('[data-lib-count]');
    if (badge) {
      badge.textContent = kind === 'all' ? String(all.length) : kind === 'texture' ? String(texCount) : String(modCount);
    }
  });

  const tokens = (filter.q || '').trim().toLowerCase().split(/\s+/).filter(Boolean);
  let items = all.filter((item) => {
    if (filter.kind !== 'all' && item.kind !== filter.kind) return false;
    if (!tokens.length) return true;
    const hay = [item.title, item.asset_id, item.id, ...(item.tags || []), ...(item.categories || []), ...(item.authors || [])]
      .join(' ')
      .toLowerCase();
    return tokens.every((t) => hay.includes(t));
  });

  if (filter.sort === 'name') {
    items = [...items].sort((a, b) => a.title.toLowerCase().localeCompare(b.title.toLowerCase()));
  } else if (filter.sort === 'size') {
    items = [...items].sort((a, b) => b.size_bytes - a.size_bytes || b.downloaded_at - a.downloaded_at);
  } else {
    items = [...items].sort((a, b) => b.downloaded_at - a.downloaded_at || a.title.localeCompare(b.title));
  }

  if (!ctx.state.libraryLoaded && !all.length) {
    grid.innerHTML = Array.from({ length: 6 }, () => `
      <div class="asset-card skeleton-card" aria-hidden="true">
        <div class="skeleton skeleton-media"></div>
        <div class="card-body">
          <div class="skeleton skeleton-line w-70"></div>
          <div class="skeleton skeleton-line w-45"></div>
          <div class="skeleton skeleton-line w-55 short"></div>
        </div>
      </div>`).join('');
    return;
  }

  if (ctx.state.libraryError && !all.length) {
    grid.innerHTML = `
      <div class="state-box grid-empty error-state">
        <div class="state-icon">${icon('alert', 28)}</div>
        <h3>无法读取本地资产库</h3>
        <p>${esc(ctx.state.libraryError)}</p>
        <button class="btn ghost" data-lib-action="retry" type="button">${icon('refresh', 15)} 重新加载</button>
      </div>`;
    return;
  }

  if (!all.length) {
    grid.innerHTML = `
      <div class="state-box grid-empty">
        <div class="state-icon">${icon('library', 32)}</div>
        <h3>本地资产库还是空的</h3>
        <p>从 Poly Haven 抓取你的第一张 PBR 贴图或第一个 3D 模型。下载完成后会自动出现在这里，并支持实时 PBR 预览。</p>
        <button class="btn primary" data-lib-action="go-discover" type="button">去发现资源 ${icon('arrowRight', 15)}</button>
      </div>`;
    return;
  }

  if (!items.length) {
    grid.innerHTML = `
      <div class="state-box grid-empty">
        <div class="state-icon">${icon('search', 28)}</div>
        <h3>没有匹配的本地资产</h3>
        <p>当前搜索或类型筛选没有命中任何已归档资产。</p>
        <button class="btn ghost" data-lib-action="reset-filter" type="button">${icon('refresh', 15)} 清空搜索与筛选</button>
      </div>`;
    return;
  }

  grid.innerHTML = items.map(localCardHtml).join('');
}

function isPreviewableSummary(item) {
  if (item.kind === 'texture') {
    const fmt = String(item.format || '').toLowerCase();
    return IMAGE_EXTS.has(fmt) || fmt === 'zip';
  }
  const fmt = String(item.format || '').toLowerCase();
  if (MODEL_PREVIEW_EXTS.includes(fmt)) return true;
  // ambientCG 模型归档的 format 是质量包 id（如 sq_png），解压后包含 OBJ/MTL。
  if (/^(sq|hq|lq)_(png|jpg|jpeg)$/.test(fmt)) return true;
  const groups = (item.groups || []).map((g) => String(g).toLowerCase());
  return groups.includes('obj') || groups.includes('gltf');
}

function localCardHtml(item) {
  const previewable = isPreviewableSummary(item);
  const cover = item.has_cover && item.exists
    ? `<img src="${esc(item.cover_url)}" alt="${esc(item.title)}" loading="lazy" decoding="async">`
    : `<div class="local-cover-placeholder">${icon(item.kind === 'model' ? 'cube' : 'texture', 44)}<span>${esc(item.format.toUpperCase())}</span></div>`;
  const missing = item.exists ? '' : `<div class="missing-overlay">${icon('alert', 16)} 本地目录缺失</div>`;
  return `
  <article class="asset-card local-card" data-local-id="${esc(item.id)}" tabindex="0" role="button" aria-label="${esc(item.title)}">
    <div class="card-media local-cover">
      ${cover}
      <div class="card-flags">
        <span class="kind-tag ${item.kind === 'model' ? 'model' : 'texture'}">${item.kind === 'model' ? icon('cube', 12) : icon('texture', 12)} ${kindLabel(item.kind)}</span>
        <span class="local-flag">${icon('check', 12)} 已归档</span>
      </div>
      <span class="res-flag">${esc(formatResolutionLabel(item.resolution))} · ${esc(item.format.toUpperCase())}</span>
      <span class="card-quick">${previewable ? `${icon('rotate', 14)} 实时预览` : `查看详情 ${icon('arrowRight', 14)}`}</span>
      ${missing}
    </div>
    <div class="card-body">
      <h3 class="card-title" title="${esc(item.title)}">${esc(item.title)}</h3>
      <div class="card-sub">${esc(categorySubtitle(item.categories))}</div>
      <div class="card-meta">
        <span class="card-size">${formatBytes(item.size_bytes)}</span>
        <span>${item.file_count} 个文件</span>
        <span class="card-res">${esc(timeAgo(item.updated_at))}归档</span>
      </div>
    </div>
  </article>`;
}

/* ------------------------------------------------------------------ */
/* Local asset drawer                                                  */
/* ------------------------------------------------------------------ */

function previewKindLocal(detail) {
  const files = detail.files || [];
  if (detail.kind === 'texture') {
    return files.some((f) => IMAGE_EXTS.has(extOf(f.rel_path))) ? 'texture' : null;
  }
  if (detail.kind === 'model') {
    return files.some((f) => MODEL_PREVIEW_EXTS.includes(extOf(f.rel_path))) ? 'model' : null;
  }
  return null;
}

function previewModelExt(detail) {
  const files = detail?.files || [];
  // Prefer self-contained GLB, then glTF, then OBJ.
  for (const ext of ['glb', 'gltf', 'obj']) {
    if (files.some((f) => extOf(f.rel_path) === ext)) return ext;
  }
  return '';
}

function previewModelBadge(detail) {
  const ext = previewModelExt(detail);
  return ext === 'glb' ? 'GLB · 实时预览' : (ext === 'gltf' ? 'glTF · 实时预览' : (ext === 'obj' ? 'OBJ · 实时预览' : '3D · 实时预览'));
}

function providerDisplayName(provider, ctxState) {
  const info = (ctxState?.providersData?.active || []).find((p) => p.id === provider);
  if (info?.name) return info.name;
  const map = {
    polyhaven: 'Poly Haven',
    ambientcg: 'ambientCG',
    polypizza: 'Poly Pizza',
    sketchfab: 'Sketchfab',
    cgbookcase: 'CGBookcase',
    texturecan: 'TextureCan',
    sharetextures: 'ShareTextures',
    kenney: 'Kenney',
    smithsonian: 'Smithsonian 3D',
  };
  return map[String(provider || '').toLowerCase()] || String(provider || '未知来源');
}

function groupLabel(group, kind) {
  const key = String(group || '').toLowerCase();
  if (kind === 'model') return MODEL_LABELS[key] || String(group).toUpperCase();
  return MAP_LABELS[key] || group || '文件';
}

// Model files are grouped under the model format, so infer the texture channel
// from the file name (e.g. Armchair_01_nor_gl_1k.jpg -> 法线 (OpenGL)).
function textureChannelLabel(file, kind) {
  if (kind !== 'model') return groupLabel(file.group, kind);
  if (String(file.group || '').toLowerCase() === 'preview' || /(^|\/)preview(\.|_)/.test(String(file.rel_path || '').toLowerCase())) {
    return MAP_LABELS.preview;
  }
  const path = String(file.rel_path || '').toLowerCase();
  if (/normalgl|nor_gl|normal_gl|normal[-_]opengl/.test(path)) return MAP_LABELS.nor_gl;
  if (/normaldx|nor_dx|normal_dx|normal[-_]directx/.test(path)) return MAP_LABELS.nor_dx;
  if (/ambientocclusion|ambient_occlusion|ambient-occlusion|occlusion|(^|[_\-])ao([_\-.]|$)/.test(path)) return MAP_LABELS.ao;
  if (/roughness|rough/.test(path)) return MAP_LABELS.rough;
  if (/metalness|metallic|metal/.test(path)) return MAP_LABELS.metal;
  if (/displacement|disp|height/.test(path)) return MAP_LABELS.displacement;
  if (/basecolor|base_color|albedo|diffuse|(^|[_\-])color([_\-.]|$)/.test(path)) return MAP_LABELS.diffuse;
  if (/emissive|emission/.test(path)) return MAP_LABELS.emissive;
  if (/opacity|alpha/.test(path)) return MAP_LABELS.alpha;
  if (/specular|(^|[_\-])spec([_\-.]|$)/.test(path)) return MAP_LABELS.spec;
  if (/bump/.test(path)) return MAP_LABELS.bump;
  if (/normal/.test(path)) return MAP_LABELS.nor_gl;
  return '内嵌贴图';
}

function dimensionsText(detail) {
  const dims = detail.dimensions || [];
  if (!dims.length) return '—';
  const fmt = (v) => {
    const m = v / 1000;
    return m >= 10 ? m.toFixed(1) : m >= 1 ? m.toFixed(2) : m.toFixed(3);
  };
  return `${dims.slice(0, 3).map(fmt).join(' × ')} m`;
}

function maxResText(detail) {
  const max = detail.max_resolution?.[0];
  return max ? `${Math.round(max / 1024)}K` : '—';
}

function loadingDrawerHtml() {
  return `
    <div class="drawer-loading">
      <button class="drawer-close" data-local-action="close-drawer" type="button" aria-label="关闭详情">${icon('close', 18)}</button>
      <span class="spinner large"></span>
      <strong>正在读取本地资产信息…</strong>
      <small>检查文件、封面与元数据</small>
    </div>`;
}

function errorDrawerHtml(message) {
  return `
    <div class="drawer-loading">
      <button class="drawer-close" data-local-action="close-drawer" type="button" aria-label="关闭详情">${icon('close', 18)}</button>
      <div class="state-icon">${icon('alert', 26)}</div>
      <strong>无法读取本地资产</strong>
      <small>${esc(message)}</small>
      <button class="btn ghost small" data-local-action="retry-detail" type="button">${icon('refresh', 14)} 重试</button>
    </div>`;
}

function localDrawerHtml(col) {
  if (col.loading) return loadingDrawerHtml();
  if (col.error) return errorDrawerHtml(col.error);
  const d = col.detail;
  if (!d) return loadingDrawerHtml();

  const previewable = Boolean(previewKindLocal(d));
  const isModel = d.kind === 'model';
  const imageFiles = (d.files || []).filter((f) => IMAGE_EXTS.has(extOf(f.rel_path)));
  const labelInitial = previewable
    ? (isModel ? previewModelBadge(d) : 'PBR 材质球 · 实时预览')
    : '静态封面';

  const metaInfo = d.meta || {};
  const providerName = providerDisplayName(d.provider, col.ctxState);
  const licenseText = metaInfo.license || '见来源页面';
  const authors = d.authors?.length ? d.authors.join('、') : '—';
  const popularityCell = metaInfo.likes != null
    ? ['点赞 / 浏览', `${formatNumber(metaInfo.likes || 0)} / ${metaInfo.views != null ? formatNumber(metaInfo.views) : '—'}`]
    : ['下载量', `${formatNumber(metaInfo.downloads || 0)} 次`];
  const metaCells = isModel
    ? [
        ['作者', authors],
        ['物理尺寸', dimensionsText(d)],
        ['面数', d.polycount ? `${formatInt(d.polycount)} 三角面` : '—'],
        ['最高贴图', maxResText(d)],
        ['来源站点', providerName],
        ['许可', licenseText],
        popularityCell,
      ]
    : [
        ['作者', authors],
        ['物理尺寸', dimensionsText(d)],
        ['最高分辨率', d.max_resolution?.[0] ? `${Math.round(d.max_resolution[0] / 1024)}K（${formatInt(d.max_resolution[0])} px）` : '—'],
        ['文件数量', `${d.files.length} 个文件`],
        ['来源站点', providerName],
        ['许可', licenseText],
        popularityCell,
      ];

  const channelStrip = imageFiles.length
    ? `
      <div class="detail-section">
        <div class="section-head">
          <h4>${isModel ? '模型贴图' : '贴图通道'}</h4>
          <span>${imageFiles.length} 张${isModel ? '内嵌' : '可预览'}贴图 · 点击在新窗口打开</span>
        </div>
        <div class="map-strip">
          ${imageFiles.map((f) => `
            <a class="map-thumb" href="${esc(f.url)}" target="_blank" rel="noopener" title="${esc(f.rel_path)}">
              <div class="map-thumb-img"><img src="${esc(f.url)}" alt="${esc(textureChannelLabel(f, d.kind))}" loading="lazy"></div>
              <div class="map-thumb-cap">
                <strong>${esc(textureChannelLabel(f, d.kind))}</strong>
                <span>${esc(extOf(f.rel_path).toUpperCase())} · ${formatBytes(f.size)}</span>
              </div>
            </a>`).join('')}
        </div>
      </div>`
    : '';

  const formatNote = !previewable
    ? `<div class="detail-note">${icon('info', 15)}<span>${isModel
        ? '该模型格式暂不支持浏览器实时预览（支持 glTF / GLB / OBJ）。可打开所在文件夹在 DCC 软件中查看，或重新下载可预览的格式。'
        : '该贴图格式无法被浏览器直接解码为材质球，可点击右侧「打开所在文件夹」在 DCC 软件中查看完整通道。'}</span></div>`
    : '';

  const tagsHtml = [
    ...(d.categories || []).slice(0, 8).map((c) => `<span class="tag-chip category">${esc(categoryLabel(c))}</span>`),
    ...(d.tags || []).slice(0, 10).map((t) => `<span class="tag-chip">${esc(t.replace(/_/g, ' '))}</span>`),
  ].join('');

  return `
  <div class="drawer-scroll">
    <div class="viewer-shell" id="local-viewer-shell">
      <div id="local-viewer" class="viewer-host"></div>
      <div class="viewer-topbar">
        <span class="viewer-label"><i></i><span class="viewer-label-text">${labelInitial}</span></span>
        <div class="viewer-controls ${previewable ? '' : 'hidden'}">
          <button class="viewer-btn active" data-local-action="viewer-rotate" type="button" title="自动旋转" aria-label="自动旋转">${icon('rotate', 15)}</button>
          ${isModel ? `<button class="viewer-btn" data-local-action="viewer-wire" type="button" title="线框模式" aria-label="线框模式">${icon('wire', 15)}</button>` : ''}
          <button class="viewer-btn" data-local-action="viewer-reset" type="button" title="重置视角" aria-label="重置视角">${icon('target', 15)}</button>
        </div>
      </div>
      <div class="viewer-hint ${previewable ? '' : 'hidden'}">拖拽旋转 · 滚轮缩放</div>
    </div>

    <div class="drawer-body">
      <button class="drawer-close" data-local-action="close-drawer" type="button" aria-label="关闭详情">${icon('close', 18)}</button>
      <div class="drawer-kicker">LOCAL ASSET · ${esc(d.provider.toUpperCase())}</div>
      <div class="drawer-title-row">
        <h2>${esc(d.title)}</h2>
        <span class="local-pill">${icon('check', 12)} 已归档本地</span>
      </div>
      <p class="drawer-desc">${esc(d.description || metaInfo.attributes?.attribution || '该资源暂无描述。')}</p>

      <div class="local-spec-row">
        <span class="spec-pill accent">${esc(formatResolutionLabel(d.resolution))}</span>
        <span class="spec-pill accent">${esc(d.format.toUpperCase())}</span>
        <span class="spec-pill">${formatBytes(d.size_bytes)}</span>
        <span class="spec-pill">${d.file_count} 个文件</span>
        <span class="spec-pill">${esc(formatDate(d.downloaded_at))} 归档</span>
      </div>

      <div class="local-actions">
        <button class="btn primary" data-local-action="open-folder" type="button">${icon('folder', 16)} 打开所在文件夹</button>
        <button class="btn danger-ghost" data-local-action="delete-asset" type="button">${icon('trash', 15)} 删除资产</button>
      </div>
      <div class="path-box">
        <span>本地路径</span>
        <code title="${esc(d.dir_path)}">${esc(d.dir_path)}</code>
      </div>

      <div class="detail-tabs" role="tablist">
        <button class="tab-btn ${col.tab === 'overview' ? 'active' : ''}" data-local-tab="overview" type="button" role="tab" aria-selected="${col.tab === 'overview'}">概览</button>
        <button class="tab-btn ${col.tab === 'files' ? 'active' : ''}" data-local-tab="files" type="button" role="tab" aria-selected="${col.tab === 'files'}">文件 <span>${d.files.length}</span></button>
      </div>

      <div class="tab-panel" data-panel="overview" ${col.tab === 'overview' ? '' : 'hidden'}>
        ${formatNote}
        ${channelStrip}
        <div class="detail-section">
          <div class="section-head"><h4>资产信息</h4><span>下载完成后快照 · 离线可用</span></div>
          <div class="meta-grid">
            ${metaCells.map(([label, value]) => `<div class="meta-cell"><span>${esc(label)}</span><strong title="${esc(value)}">${esc(value)}</strong></div>`).join('')}
          </div>
        </div>
        ${tagsHtml ? `<div class="detail-section"><div class="section-head"><h4>分类与标签</h4></div><div class="tag-row">${tagsHtml}</div></div>` : ''}
      </div>

      <div class="tab-panel" data-panel="files" ${col.tab === 'files' ? '' : 'hidden'}>
        <div class="file-table-wrap">
          <table class="file-table">
            <thead><tr><th>文件</th><th>通道 / 格式</th><th class="col-size">大小</th><th class="col-md5">MD5</th></tr></thead>
            <tbody>
              ${d.files.map((f) => {
                const linkable = IMAGE_EXTS.has(extOf(f.rel_path)) || ['gltf', 'glb', 'obj'].includes(extOf(f.rel_path));
                const nameHtml = linkable
                  ? `<a href="${esc(f.url)}" target="_blank" rel="noopener">${esc(f.rel_path)}</a>`
                  : `<span>${esc(f.rel_path)}</span>`;
                return `
                  <tr>
                    <td class="col-path">${nameHtml}</td>
                    <td><span class="group-chip">${esc(groupLabel(f.group, d.kind))}</span></td>
                    <td class="col-size mono">${formatBytes(f.size)}</td>
                    <td class="col-md5 mono" title="${esc(f.md5)}">${esc(String(f.md5 || '').slice(0, 8))}…</td>
                  </tr>`;
              }).join('')}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  </div>`;
}

export function openLocalDrawer(id, ctx) {
  if (!id) return;
  const seq = ++localDrawerSeq;
  const col = {
    id,
    detail: null,
    loading: true,
    error: '',
    tab: 'overview',
    viewer: null,
    viewerToken: 0,
    ctxState: ctx.state,
  };
  ctx.state.localDrawer = col;

  ctx.openDrawer(loadingDrawerHtml(), {
    onClose: () => {
      localDrawerSeq += 1;
      col.viewerToken += 1;
      if (col.viewer) {
        try { col.viewer.dispose(); } catch { /* ignore */ }
        col.viewer = null;
      }
      if (ctx.state.localDrawer === col) ctx.state.localDrawer = null;
    },
  });

  const aside = document.querySelector('#drawer-root .drawer');
  if (!aside) return;

  aside.addEventListener('click', async (event) => {
    const tabBtn = event.target.closest('[data-local-tab]');
    if (tabBtn) {
      switchLocalTab(col, tabBtn.dataset.localTab);
      return;
    }
    const actionEl = event.target.closest('[data-local-action]');
    if (!actionEl) return;
    const action = actionEl.dataset.localAction;

    if (action === 'close-drawer') {
      ctx.closeDrawer();
      return;
    }
    if (action === 'retry-detail') {
      fetchLocalDetail(col, ctx, seq);
      return;
    }
    const d = col.detail;
    if (!d) return;

    if (action === 'open-folder') {
      actionEl.disabled = true;
      try {
        await api(`/api/library/${encodeURIComponent(d.id)}/open`, { method: 'POST' });
      } catch (err) {
        toast(err?.message || '无法打开文件夹', 'error');
      } finally {
        actionEl.disabled = false;
      }
      return;
    }
    if (action === 'delete-asset') {
      confirmDeleteLocal(col, ctx);
      return;
    }
    if (action === 'retry-viewer') {
      mountLocalViewer(col, ctx);
      return;
    }
    if (action === 'viewer-rotate') {
      const on = actionEl.classList.toggle('active');
      col.viewer?.setAutoRotate(on);
      return;
    }
    if (action === 'viewer-wire') {
      const on = actionEl.classList.toggle('active');
      col.viewer?.setWireframe(on);
      return;
    }
    if (action === 'viewer-reset') {
      col.viewer?.resetView();
    }
  });

  fetchLocalDetail(col, ctx, seq);
}

async function fetchLocalDetail(col, ctx, seq) {
  col.loading = true;
  col.error = '';
  ctx.setDrawerContent(loadingDrawerHtml());
  try {
    const detail = await api(libraryAssetUrl(col.id));
    if (seq !== localDrawerSeq || ctx.state.localDrawer !== col) return;
    col.detail = detail;
    col.loading = false;
    ctx.setDrawerContent(localDrawerHtml(col));
    raiseDrawerCloseButton(ctx);
    mountLocalViewer(col, ctx);
  } catch (err) {
    if (seq !== localDrawerSeq || ctx.state.localDrawer !== col) return;
    col.loading = false;
    col.error = err?.message || '读取本地资产失败';
    ctx.setDrawerContent(errorDrawerHtml(col.error));
    raiseDrawerCloseButton(ctx);
  }
}

// In the local drawer the close button lives inside the scrolled body; mirror it
// as a fixed top-right button for convenience. The one in the media area stays.
function raiseDrawerCloseButton(ctx) {
  // no-op hook kept for layout-specific tweaks; close button is rendered in body.
  void ctx;
}

function switchLocalTab(col, tab) {
  if (tab !== 'overview' && tab !== 'files') return;
  col.tab = tab;
  const aside = document.querySelector('#drawer-root .drawer');
  if (!aside) return;
  aside.querySelectorAll('[data-local-tab]').forEach((btn) => {
    const active = btn.dataset.localTab === tab;
    btn.classList.toggle('active', active);
    btn.setAttribute('aria-selected', String(active));
  });
  aside.querySelectorAll('[data-panel]').forEach((panel) => {
    panel.hidden = panel.dataset.panel !== tab;
  });
}

async function mountLocalViewer(col, ctx) {
  const d = col.detail;
  const host = document.querySelector('#drawer-root #local-viewer');
  const shell = document.querySelector('#drawer-root #local-viewer-shell');
  if (!d || !host || !shell) return;

  const token = ++col.viewerToken;
  if (col.viewer) {
    try { col.viewer.dispose(); } catch { /* ignore */ }
    col.viewer = null;
  }

  const kind = previewKindLocal(d);
  const labelEl = shell.querySelector('.viewer-label-text');
  const controlsEl = shell.querySelector('.viewer-controls');
  const hintEl = shell.querySelector('.viewer-hint');

  if (!kind) {
    shell.classList.remove('is-loading');
    controlsEl?.classList.add('hidden');
    hintEl?.classList.add('hidden');
    if (labelEl) labelEl.textContent = '静态封面';
    renderViewerFallback(host, d, null);
    return;
  }

  shell.classList.add('is-loading');
  controlsEl?.classList.remove('hidden');
  hintEl?.classList.remove('hidden');
  if (labelEl) labelEl.textContent = kind === 'model' ? previewModelBadge(d) : 'PBR 材质球 · 实时预览';
  host.innerHTML = `
    <div class="viewer-loader">
      <span class="spinner"></span>
      <strong>${kind === 'model' ? '正在加载 3D 模型…' : '正在装填 PBR 材质球…'}</strong>
      <small>${kind === 'model' ? '解析网格、材质与贴图引用' : '加载漫反射、法线、粗糙度等贴图通道'}</small>
    </div>
    <div id="local-viewer-stage" class="viewer-stage"></div>`;

  const stage = host.querySelector('#local-viewer-stage');
  try {
    const mod = await import('./viewer.js');
    const controller = await mod.mountPreview(stage, d);
    if (token !== col.viewerToken || ctx.state.localDrawer !== col) {
      try { controller.dispose(); } catch { /* ignore */ }
      return;
    }
    host.querySelector('.viewer-loader')?.remove();
    shell.classList.remove('is-loading');
    col.viewer = controller;
    // Reset viewer control states for the freshly mounted preview.
    const rotateBtn = shell.querySelector('[data-local-action="viewer-rotate"]');
    const wireBtn = shell.querySelector('[data-local-action="viewer-wire"]');
    rotateBtn?.classList.add('active');
    wireBtn?.classList.remove('active');
  } catch (err) {
    if (token !== col.viewerToken || ctx.state.localDrawer !== col) return;
    shell.classList.remove('is-loading');
    controlsEl?.classList.add('hidden');
    hintEl?.classList.add('hidden');
    renderViewerFallback(host, d, err?.message || '预览初始化失败', true);
  }
}

function renderViewerFallback(host, detail, errorMessage = null, canRetry = false) {
  const kind = previewKindLocal(detail);
  const msg = errorMessage
    ? `实时预览失败：${errorMessage}`
    : (detail.kind === 'model'
      ? '该格式暂不支持浏览器实时预览（支持 glTF / GLB / OBJ），可在 DCC 软件中查看。'
      : '该格式无法在浏览器中解码为 PBR 材质球，可在 DCC 软件中查看完整通道。');
  const retry = canRetry && kind
    ? `<button class="mini-btn" data-local-action="retry-viewer" type="button">重试预览</button>`
    : '';

  if (detail.has_cover && detail.exists) {
    host.innerHTML = `
      <img class="viewer-cover" src="${esc(detail.cover_url)}" alt="${esc(detail.title)}">
      <div class="viewer-fallback-bar">
        <span>${icon('info', 14)} ${esc(msg)}</span>${retry}
      </div>`;
  } else {
    host.innerHTML = `
      <div class="viewer-placeholder">
        ${icon(detail.kind === 'model' ? 'cube' : 'texture', 40)}
        <strong>${errorMessage ? '实时预览暂不可用' : '暂无离线预览'}</strong>
        <p>${esc(msg)}</p>
        ${retry}
      </div>`;
  }
}

function confirmDeleteLocal(col, ctx) {
  const d = col.detail;
  if (!d) return;
  confirmDialog({
    title: '删除本地资产？',
    body: `
      <p>将永久删除 <strong>${esc(d.title)}</strong> 的本地版本（${esc(formatResolutionLabel(d.resolution))} · ${esc(d.format.toUpperCase())}）。</p>
      <div class="confirm-box">
        <div><span>涉及文件</span><strong>${d.file_count} 个</strong></div>
        <div><span>释放空间</span><strong>${formatBytes(d.size_bytes)}</strong></div>
      </div>
      <p class="confirm-path"><code>${esc(d.dir_path)}</code></p>
      <p class="confirm-warn">${icon('alert', 14)} 文件将从磁盘移除，此操作不可撤销；不会自动移除对应的下载任务记录。</p>`,
    confirmLabel: '确认删除',
    danger: true,
    onConfirm: async () => {
      await api(`/api/library/${encodeURIComponent(d.id)}`, { method: 'DELETE' });
      ctx.closeDrawer();
      await Promise.allSettled([ctx.reloadLibrary(), ctx.refreshOverview(false)]);
      updateLibraryView(ctx);
      toast(`已删除本地资产：${d.title}`, 'success');
    },
  });
}

/* ------------------------------------------------------------------ */
/* Add local PBR textures                                              */
/* ------------------------------------------------------------------ */

function detectTextureChannel(name = '') {
  const s = String(name).toLowerCase().replace(/\.[^.]+$/, '');
  const token = (word) => new RegExp(`(^|[^a-z])${word}([^a-z]|$)`).test(s);
  if (/normalgl|normal_gl|normal-gl|nor_gl|nor-gl|opengl/.test(s)) return 'nor_gl';
  if (/normaldx|normal_dx|normal-dx|nor_dx|nor-dx|directx/.test(s) || token('dx')) return 'nor_dx';
  if (token('arm') || token('orm')) return 'arm';
  if (/ambientocclusion|occlusion/.test(s) || token('ao')) return 'ao';
  if (/roughness/.test(s) || token('rough')) return 'rough';
  if (/metalness|metallic/.test(s) || token('metal')) return 'metal';
  if (/displacement|height/.test(s) || token('disp') || token('bump')) return 'displacement';
  if (/basecolor|base_color|base-color|albedo|diffuse|color/.test(s) || token('col')) return 'diffuse';
  if (/emissive|emission/.test(s)) return 'emissive';
  if (token('opacity') || token('alpha')) return 'alpha';
  if (/specular/.test(s) || token('spec')) return 'spec';
  if (/normal/.test(s) || token('nrm') || token('nor')) return 'nor_gl';
  return 'preview';
}

function openImportTextureModal(ctx) {
  const body = document.createElement('div');
  body.className = 'texture-import';
  body.innerHTML = `
    <p class="texture-import-lead">选择本地 PBR 贴图文件（可一次选中同一套贴图的漫反射、法线、粗糙度、AO、金属度、高度等通道），系统会按文件名自动识别通道、推断分辨率并生成缩略图，然后归档到本地资产库。</p>
    <label class="texture-import-drop" for="import-texture-files">
      <span class="texture-import-drop-icon">${icon('upload', 26)}</span>
      <strong>点击选择贴图文件</strong>
      <span>支持 PNG / JPG / WebP / TGA / BMP / TIF / EXR / HDR，可多选（最多 256 个）</span>
      <input id="import-texture-files" type="file" multiple accept="image/png,image/jpeg,image/webp,.tga,.bmp,.tif,.tiff,.exr,.hdr">
    </label>
    <div class="texture-import-picked" id="import-texture-picked" hidden></div>
    <label class="texture-import-title">
      <span>贴图名称（可选）</span>
      <input class="input" id="import-texture-title" type="text" maxlength="120" placeholder="留空则从文件名自动推断，例如 Brick_Wall_006_4K_Diffuse.png → Brick Wall 006">
    </label>
    <p class="texture-import-note">${icon('info', 14)} 导入只会复制文件到本地资产库，不会修改或删除原始文件。文件名包含 BaseColor / Normal / Roughness / Metalness / AO / ARM / Height 等关键词时会自动归入对应通道，供材质球预览使用。</p>`;

  openModal({
    title: '添加贴图到本地库',
    body: body.innerHTML,
    className: 'import-modal',
    actions: [
      { label: '取消', kind: 'ghost' },
      {
        label: '导入贴图',
        kind: 'primary',
        iconName: 'upload',
        id: 'import-texture-submit',
        onClick: async () => {
          const input = document.getElementById('import-texture-files');
          const files = input?.files ? Array.from(input.files) : [];
          if (!files.length) {
            toast('请先选择至少一个贴图文件', 'error');
            return false;
          }
          const form = new FormData();
          for (const file of files) form.append('files', file, file.name);
          const titleInput = document.getElementById('import-texture-title');
          if (titleInput?.value.trim()) form.append('title', titleInput.value.trim());
          const detail = await api('/api/library/import-texture', { method: 'POST', body: form });
          toast(`已添加贴图「${detail.title}」`, 'success');
          await Promise.all([ctx.reloadLibrary(), ctx.refreshOverview?.(false)]);
          updateLibraryView(ctx);
          if (ctx.state.page === 'library') {
            setTimeout(() => openLocalDrawer(detail.id, ctx), 80);
          }
          return true;
        },
      },
    ],
  });

  const input = document.getElementById('import-texture-files');
  const picked = document.getElementById('import-texture-picked');
  if (!input || !picked) return;
  input.addEventListener('change', () => {
    const files = Array.from(input.files || []);
    if (!files.length) {
      picked.hidden = true;
      picked.innerHTML = '';
      return;
    }
    const channels = new Map();
    for (const file of files) {
      const ch = detectTextureChannel(file.name);
      channels.set(ch, (channels.get(ch) || 0) + 1);
    }
    const pills = [...channels.entries()]
      .map(([ch, count]) => `<span class="texture-import-pill">${esc(MAP_LABELS[ch] || ch)}${count > 1 ? ` ×${count}` : ''}</span>`)
      .join('');
    picked.hidden = false;
    picked.innerHTML = `
      <div class="texture-import-picked-head"><strong>已选择 ${files.length} 个文件</strong><span>识别到 ${channels.size} 类通道</span></div>
      <div class="texture-import-pills">${pills}</div>
      <ul class="texture-import-filelist">
        ${files.slice(0, 8).map((f) => `<li><span>${esc(f.name)}</span><em>${esc(MAP_LABELS[detectTextureChannel(f.name)] || '预览图')}</em></li>`).join('')}
        ${files.length > 8 ? `<li class="more">…以及另外 ${files.length - 8} 个文件</li>` : ''}
      </ul>`;
  });
}

/* ------------------------------------------------------------------ */
/* Integrity verification                                              */
/* ------------------------------------------------------------------ */

const PROBLEM_LABELS = {
  missing_dir: '资产目录缺失',
  missing_files: '文件缺失',
  size_mismatch: '文件大小不一致',
  missing_and_size_mismatch: '文件缺失且大小不一致',
};

export async function verifyLibrary(ctx) {
  try {
    const report = await api('/api/library/verify', { method: 'POST' });
    const healthy = report.issues.length === 0;
    let body;
    if (report.checked_assets === 0) {
      body = `<div class="verify-banner neutral">${icon('info', 18)}<div><strong>本地资产库为空</strong><span>还没有可校验的本地资产。</span></div></div>`;
    } else if (healthy) {
      body = `
        <div class="verify-banner ok">${icon('shield', 20)}<div><strong>全部资产校验通过</strong><span>${report.checked_assets} 项资产、${report.checked_files} 个文件均存在且大小一致。</span></div></div>`;
    } else {
      body = `
        <div class="verify-banner bad">${icon('alert', 20)}<div><strong>发现 ${report.issues.length} 项异常资产</strong><span>共检查 ${report.checked_assets} 项资产、${report.checked_files} 个文件，${report.healthy_assets} 项健康。</span></div></div>
        <div class="verify-issues">
          ${report.issues.map((issue) => `
            <div class="verify-issue">
              <div class="verify-issue-head">
                <strong>${esc(issue.title)}</strong>
                <span class="issue-badge">${esc(PROBLEM_LABELS[issue.problem] || issue.problem)}</span>
              </div>
              <div class="verify-issue-kind">${esc(kindLabel(issue.kind))} · ${esc(issue.id)}</div>
              ${(issue.missing || []).length ? `<div class="verify-detail"><span>缺失文件</span><ul>${issue.missing.slice(0, 12).map((m) => `<li><code>${esc(m)}</code></li>`).join('')}${issue.missing.length > 12 ? `<li>…以及另外 ${issue.missing.length - 12} 个文件</li>` : ''}</ul></div>` : ''}
              ${(issue.size_mismatch || []).length ? `<div class="verify-detail"><span>大小不一致</span><ul>${issue.size_mismatch.slice(0, 12).map((m) => `<li><code>${esc(m.path)}</code> · 期望 ${formatBytes(m.expected)}，实际 ${formatBytes(m.actual)}</li>`).join('')}</ul></div>` : ''}
            </div>`).join('')}
        </div>`;
    }
    openModal({
      title: '本地资产完整性校验',
      body: `<div class="verify-report">${body}<p class="verify-time">校验时间：${esc(formatDate(report.checked_at))}</p></div>`,
      actions: [{ label: healthy ? '完成' : '知道了', kind: 'primary', autofocus: true }],
    });
  } catch (err) {
    toast(err?.message || '校验失败', 'error');
  }
}