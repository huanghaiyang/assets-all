import { api } from './api.js';
import { toast, isModalOpen, closeModal, debounce, formatInt } from './ui.js';
import { renderDiscover, refreshCatalog, loadCatalog } from './discover.js';
import { renderDownloads, updateDownloadsView } from './downloads.js';
import { renderLibrary, updateLibraryView, openLocalDrawer } from './library.js';
import { renderProviders } from './providers.js';
import { renderExternal } from './external.js';
import { renderSettings } from './settings.js';

const PAGES = ['discover', 'downloads', 'library', 'providers', 'external', 'settings'];
const ACTIVE_JOB_STATUSES = ['queued', 'running', 'verifying'];

const state = {
  page: '',
  overview: null,
  settings: null,
  catalog: {
    provider: 'polyhaven',
    kind: 'all',
    q: '',
    category: '',
    sort: 'popular',
    page: 1,
    pageSize: 48,
    requestId: 0,
    items: [],
    total: 0,
    totalPages: 0,
    facets: [],
    kindCounts: { texture: 0, model: 0 },
    fetchedAt: 0,
    stale: false,
    warning: null,
    error: null,
    loading: false,
    loadingMore: false,
    loadedOnce: false,
  },
  assetDrawer: null,
  localDrawer: null,
  pendingLibraryOpen: null,
  jobs: [],
  jobsLoaded: false,
  library: [],
  libraryLoaded: false,
  libraryError: null,
  libraryFilter: { q: '', kind: 'all', sort: 'recent' },
  localIndex: new Map(),
  providersData: null,
  health: null,
};

/* ------------------------------------------------------------------ */
/* Polling + sidebar state                                             */
/* ------------------------------------------------------------------ */

let pollTimer = null;
let pollTickRunning = false;
let jobsRequestRunning = false;
let jobsErrorNotified = false;
let activeDrawerOnClose = null;
let activePageCleanup = null;
const knownJobStatus = new Map();

function cleanupActivePage() {
  if (typeof activePageCleanup !== 'function') return;
  const cleanup = activePageCleanup;
  activePageCleanup = null;
  try {
    cleanup();
  } catch (err) {
    console.error(err);
  }
}

function isActiveStatus(status) {
  return ACTIVE_JOB_STATUSES.includes(status);
}

function pollDelay() {
  const hasActive = state.jobs.some((j) => isActiveStatus(j.status));
  if (hasActive) return 850;
  if (state.page === 'downloads') return 1800;
  return 3000;
}

function restartPollSoon(delay = 80) {
  clearTimeout(pollTimer);
  pollTimer = setTimeout(pollTick, delay);
}

async function pollTick() {
  if (pollTickRunning) return;
  pollTickRunning = true;
  try {
    if (!document.hidden) await refreshJobs();
  } finally {
    pollTickRunning = false;
    clearTimeout(pollTimer);
    pollTimer = setTimeout(pollTick, pollDelay());
  }
}

/* ------------------------------------------------------------------ */
/* Data loading                                                        */
/* ------------------------------------------------------------------ */

function buildLocalIndex(items) {
  const map = new Map();
  for (const item of items) {
    const key = `${item.provider}:${item.asset_id}`;
    const arr = map.get(key);
    if (arr) arr.push(item);
    else map.set(key, [item]);
  }
  return map;
}

async function refreshProviders(showErrors = false) {
  try {
    const data = await api('/api/providers');
    state.providersData = data;
    updateSidebar();
    return data;
  } catch (err) {
    if (showErrors) toast(err?.message || '读取来源信息失败', 'error');
    throw err;
  }
}

async function refreshOverview(showErrors = true) {
  try {
    const overview = await api('/api/overview');
    state.overview = overview;
    updateSidebar();
    if (state.page === 'discover') updateDiscoverHeroFromOverview();
    return overview;
  } catch (err) {
    if (showErrors) toast(err?.message || '读取总览信息失败', 'error');
    throw err;
  }
}

async function reloadLibrary() {
  try {
    const items = await api('/api/library');
    state.library = Array.isArray(items) ? items : [];
    state.libraryLoaded = true;
    state.libraryError = null;
    state.localIndex = buildLocalIndex(state.library);
    updateSidebar();
    if (state.page === 'library') updateLibraryView(ctx);
    return state.library;
  } catch (err) {
    state.libraryError = err?.message || '加载本地资产库失败';
    throw err;
  }
}

async function refreshJobs() {
  if (jobsRequestRunning) return;
  jobsRequestRunning = true;
  try {
    const jobs = await api('/api/downloads');
    const list = Array.isArray(jobs) ? jobs : [];
    const completedNow = [];
    const seenIds = new Set();
    const hasKnown = knownJobStatus.size > 0;

    for (const job of list) {
      seenIds.add(job.id);
      const prev = knownJobStatus.get(job.id);
      if (hasKnown && prev && prev !== job.status) {
        if (job.status === 'completed') {
          completedNow.push(job);
          toast(`下载完成：${job.spec.asset.name} 已归档到本地资产库`, 'success', 4600);
        } else if (job.status === 'failed') {
          const reason = job.error ? ` · ${String(job.error).slice(0, 80)}` : '';
          toast(`下载失败：${job.spec.asset.name}${reason}`, 'error', 5600);
        }
      }
      knownJobStatus.set(job.id, job.status);
    }
    for (const id of [...knownJobStatus.keys()]) {
      if (!seenIds.has(id)) knownJobStatus.delete(id);
    }

    state.jobs = list;
    state.jobsLoaded = true;
    jobsErrorNotified = false;
    updateSidebar();
    if (state.page === 'downloads') updateDownloadsView(ctx);

    if (completedNow.length) {
      await Promise.allSettled([refreshOverview(false), reloadLibrary()]);
    }
  } catch (err) {
    if (!jobsErrorNotified) {
      jobsErrorNotified = true;
      toast(err?.message || '刷新下载任务失败', 'error');
    }
  } finally {
    jobsRequestRunning = false;
  }
}

function onJobCreated(job) {
  if (!job || !job.id) return;
  knownJobStatus.set(job.id, job.status);
  const rest = (state.jobs || []).filter((j) => j.id !== job.id);
  state.jobs = [job, ...rest];
  state.jobsLoaded = true;
  updateSidebar();
  if (state.page === 'downloads') updateDownloadsView(ctx);
  const assetName = job.spec?.asset?.name || '资产';
  toast(`已加入下载队列：${assetName}`, 'info');
  restartPollSoon(160);
}

async function checkHealth(showError = false) {
  const statusEl = document.getElementById('topbar-status');
  const textEl = document.getElementById('topbar-status-text');
  try {
    const health = await api('/api/health');
    state.health = health;
    statusEl?.classList.remove('offline');
    if (textEl) textEl.textContent = '本地服务在线';
  } catch (err) {
    state.health = null;
    statusEl?.classList.add('offline');
    if (textEl) textEl.textContent = '本地服务离线';
    if (showError) toast(err?.message || '无法连接本地服务', 'error');
  }
}

/* ------------------------------------------------------------------ */
/* Sidebar, hero sync                                                  */
/* ------------------------------------------------------------------ */

function updateSidebar() {
  const activePage = state.page || 'discover';
  document.querySelectorAll('#sidebar .nav-item[data-page]').forEach((btn) => {
    const active = btn.dataset.page === activePage;
    btn.classList.toggle('active', active);
    if (active) btn.setAttribute('aria-current', 'page');
    else btn.removeAttribute('aria-current');
  });

  const jobs = state.jobs || [];
  const activeJobs = jobs.filter((j) => isActiveStatus(j.status)).length;
  const runningJobs = jobs.filter((j) => j.status === 'running' || j.status === 'verifying').length;
  const badge = document.getElementById('nav-downloads-badge');
  if (badge) {
    badge.hidden = activeJobs === 0;
    badge.textContent = activeJobs > 99 ? '99+' : String(activeJobs);
    badge.classList.toggle('running', runningJobs > 0);
  }

  const libBadge = document.getElementById('nav-library-badge');
  const libCount = state.overview?.library?.count ?? (state.libraryLoaded ? state.library.length : 0);
  if (libBadge) {
    libBadge.hidden = !libCount;
    libBadge.textContent = libCount > 999 ? '999+' : String(libCount);
  }

  const versionEl = document.getElementById('app-version');
  if (versionEl && state.overview?.version) versionEl.textContent = `v${state.overview.version}`;

  const sourceText = document.getElementById('source-status-text');
  const sourceEl = document.getElementById('source-status');
  const catalog = state.overview?.catalog;
  const activeProviders = state.providersData?.active || [];
  if (sourceText) {
    if (activeProviders.length) {
      const ready = activeProviders.filter((p) => !p.requires_auth || p.auth_configured).length;
      sourceText.textContent = `${activeProviders.length} 个来源已接入 · ${ready === activeProviders.length ? '全部就绪' : `${ready} 个凭证就绪`}`;
    } else if (catalog) {
      const total = (catalog.textures || 0) + (catalog.models || 0);
      sourceText.textContent = total > 0
        ? `${formatInt(total)} 个 CC0 资产${catalog.stale ? ' · 离线缓存' : ''}`
        : 'CC0 · 已接入';
    }
  }
  if (sourceEl) sourceEl.classList.toggle('stale', Boolean(catalog?.stale));
}

function updateDiscoverHeroFromOverview() {
  const catalog = state.overview?.catalog;
  if (!catalog) return;
  const setIfDash = (id, value) => {
    const el = document.getElementById(id);
    if (el && (!el.textContent || el.textContent.trim() === '—')) el.textContent = value;
  };
  const tex = catalog.textures || 0;
  const mod = catalog.models || 0;
  setIfDash('hero-tex-count', formatInt(tex));
  setIfDash('hero-mod-count', formatInt(mod));
  setIfDash('hero-total-count', formatInt(tex + mod));
}

/* ------------------------------------------------------------------ */
/* Navigation                                                          */
/* ------------------------------------------------------------------ */

function navigate(page) {
  cleanupActivePage();
  if (!PAGES.includes(page)) page = 'discover';
  state.page = page;
  const hash = `#${page}`;
  if (location.hash !== hash) {
    history.replaceState(null, '', `${location.pathname}${location.search}${hash}`);
  }

  const searchInput = document.getElementById('global-search');
  const searchClear = document.getElementById('search-clear');
  if (page === 'discover') {
    if (searchInput) searchInput.value = state.catalog.q || '';
    searchClear?.classList.toggle('visible', Boolean(state.catalog.q));
  } else {
    if (searchInput) searchInput.value = '';
    searchClear?.classList.remove('visible');
  }

  const root = document.getElementById('main');
  if (!root) return;
  root.scrollTop = 0;

  switch (page) {
    case 'discover':
      renderDiscover(root, ctx);
      break;
    case 'downloads':
      renderDownloads(root, ctx);
      refreshJobs();
      break;
    case 'library':
      renderLibrary(root, ctx);
      break;
    case 'providers':
      renderProviders(root, ctx);
      break;
    case 'external':
      activePageCleanup = renderExternal(root, ctx) || null;
      break;
    case 'settings':
      renderSettings(root, ctx);
      break;
    default:
      break;
  }

  updateSidebar();
  window.scrollTo(0, 0);
  restartPollSoon(60);
}

/* ------------------------------------------------------------------ */
/* Drawer management                                                   */
/* ------------------------------------------------------------------ */

function openDrawer(innerHtml, { onClose } = {}) {
  if (activeDrawerOnClose) {
    const previous = activeDrawerOnClose;
    activeDrawerOnClose = null;
    try { previous(); } catch (err) { console.error(err); }
  }
  const root = document.getElementById('drawer-root');
  if (!root) return;
  root.innerHTML = `
    <div class="drawer-backdrop" data-drawer-close></div>
    <aside class="drawer" role="dialog" aria-modal="true">${innerHtml}</aside>`;
  activeDrawerOnClose = typeof onClose === 'function' ? onClose : null;
  document.body.classList.add('drawer-open');
  root.querySelector('.drawer-backdrop')?.addEventListener('click', () => closeDrawer());
}

function setDrawerContent(innerHtml) {
  const aside = document.querySelector('#drawer-root .drawer');
  if (aside) aside.innerHTML = innerHtml;
}

function closeDrawer() {
  const root = document.getElementById('drawer-root');
  if (!root || !root.firstElementChild) return;
  const callback = activeDrawerOnClose;
  activeDrawerOnClose = null;
  root.innerHTML = '';
  document.body.classList.remove('drawer-open');
  if (callback) {
    try { callback(); } catch (err) { console.error(err); }
  }
}

function hasOpenDrawer() {
  const root = document.getElementById('drawer-root');
  return Boolean(root && root.firstElementChild);
}

/* ------------------------------------------------------------------ */
/* Global search                                                       */
/* ------------------------------------------------------------------ */

const debouncedCatalogSearch = debounce(() => {
  if (state.page === 'discover') loadCatalog(ctx, { reset: true });
}, 240);

function applySearchValue(value) {
  const cat = state.catalog;
  cat.q = value;
  const searchClear = document.getElementById('search-clear');
  searchClear?.classList.toggle('visible', Boolean(value));
  const switched = state.page !== 'discover';
  if (switched) {
    if (!value.trim()) return;
    navigate('discover');
    loadCatalog(ctx, { reset: true });
  } else {
    debouncedCatalogSearch();
  }
}

function submitSearchNow(value) {
  const cat = state.catalog;
  cat.q = value;
  document.getElementById('search-clear')?.classList.toggle('visible', Boolean(value));
  if (state.page !== 'discover') navigate('discover');
  loadCatalog(ctx, { reset: true });
}

function bindGlobalEvents() {
  const sidebar = document.getElementById('sidebar');
  sidebar?.addEventListener('click', (event) => {
    const target = event.target.closest('[data-page]');
    if (!target) return;
    if (target.classList.contains('brand')) event.preventDefault();
    navigate(target.dataset.page);
  });

  const searchInput = document.getElementById('global-search');
  const searchClear = document.getElementById('search-clear');
  searchInput?.addEventListener('input', (event) => applySearchValue(event.target.value));
  searchInput?.addEventListener('keydown', (event) => {
    if (event.key === 'Enter') {
      event.preventDefault();
      submitSearchNow(event.target.value);
    } else if (event.key === 'Escape') {
      event.preventDefault();
      searchInput.value = '';
      state.catalog.q = '';
      searchClear?.classList.remove('visible');
      if (state.page === 'discover') loadCatalog(ctx, { reset: true });
      else searchInput.blur();
    }
  });
  searchClear?.addEventListener('click', () => {
    state.catalog.q = '';
    if (searchInput) {
      searchInput.value = '';
      searchInput.focus();
    }
    searchClear.classList.remove('visible');
    if (state.page === 'discover') loadCatalog(ctx, { reset: true });
  });

  document.getElementById('refresh-catalog-btn')?.addEventListener('click', () => {
    refreshCatalog(ctx);
  });

  document.addEventListener('keydown', (event) => {
    if (event.key === 'Escape') {
      if (isModalOpen()) {
        closeModal();
        return;
      }
      if (hasOpenDrawer()) {
        closeDrawer();
        return;
      }
    }
    if (event.key === '/' && !event.ctrlKey && !event.metaKey && !event.altKey) {
      const target = event.target;
      const tag = target?.tagName;
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || target?.isContentEditable) return;
      event.preventDefault();
      const input = document.getElementById('global-search');
      input?.focus();
      input?.select?.();
    }
  });

  window.addEventListener('hashchange', () => {
    const page = location.hash.replace(/^#\/?/, '');
    if (PAGES.includes(page) && page !== state.page) navigate(page);
  });

  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) {
      refreshJobs();
      restartPollSoon(700);
    }
  });
}

/* ------------------------------------------------------------------ */
/* Context handed to page modules                                      */
/* ------------------------------------------------------------------ */

const ctx = {
  state,
  navigate,
  refreshOverview,
  refreshProviders,
  refreshJobs,
  reloadLibrary,
  onJobCreated,
  openLocalAsset(localId) {
    if (!localId) return;
    closeDrawer();
    state.pendingLibraryOpen = localId;
    if (state.page !== 'library') navigate('library');
    const pending = state.pendingLibraryOpen;
    state.pendingLibraryOpen = null;
    if (pending) openLocalDrawer(pending, ctx);
  },
  openDrawer,
  setDrawerContent,
  closeDrawer,
};

/* ------------------------------------------------------------------ */
/* Boot                                                                */
/* ------------------------------------------------------------------ */

async function boot() {
  bindGlobalEvents();
  const hashPage = location.hash.replace(/^#\/?/, '');
  const initialPage = PAGES.includes(hashPage) ? hashPage : 'discover';

  // The local SQLite library responds almost instantly; loading it first makes
  // sure the discover cards already carry their "本地已有" badges on first paint.
  await Promise.allSettled([reloadLibrary(), refreshProviders(false)]);
  navigate(initialPage);

  refreshJobs();
  refreshOverview(true).catch(() => {});
  checkHealth(true);
  window.setInterval(() => checkHealth(false), 25000);
}

boot();