import { api } from './api.js';
import { icon, esc, toast } from './ui.js';

const TRAIT_SNIPPET = `#[async_trait]
pub trait AssetProvider: Send + Sync {
    fn info(&self) -> ProviderInfo;

    async fn fetch_catalog(
        &self, kind: AssetKind
    ) -> Result<Vec<AssetSummary>>;

    async fn fetch_file_catalog(
        &self, asset_id: &str, kind: AssetKind
    ) -> Result<FileCatalog>;

    async fn resolve_download(
        &self, req: &ResolveRequest
    ) -> Result<ResolvedDownload>;
}`;

const PIPELINE = [
  { n: '01', icon: 'plug', title: '来源适配器', desc: '每个站点实现统一的 AssetProvider trait，把自有 API 映射为标准模型，并注入各自的凭证策略。' },
  { n: '02', icon: 'texture', title: '文件清单解析', desc: '标准化分辨率、贴图通道、模型格式与包含文件，ZIP 包自动规划解压与通道映射。' },
  { n: '03', icon: 'download', title: '下载引擎', desc: '动态并发控制、Range 断点续传、失败重试、流式 MD5 校验、安全解压与任务取消。' },
  { n: '04', icon: 'library', title: '归档与索引', desc: '暂存目录原子提交，写入离线元数据与封面，并登记到 SQLite 资产库。' },
  { n: '05', icon: 'sparkles', title: '本地工作台', desc: '检索配置、实时下载队列、本地库管理，以及 Three.js PBR 材质球 / glTF / OBJ 实时预览。' },
];

function licenseShort(license = '') {
  if (/cc0/i.test(license) && /cc-by/i.test(license)) return 'CC0+BY';
  if (/^cc0/i.test(license)) return 'CC0';
  if (/cc/i.test(license)) return 'CC';
  return license.slice(0, 6) || '—';
}

function authPending(p) {
  return Boolean(p.requires_auth && !p.auth_configured);
}

export async function renderProviders(root, ctx) {
  if (!ctx.state.providersData) {
    root.innerHTML = `
    <section class="providers-page page-enter">
      <div class="page-head">
        <div>
          <div class="eyebrow">ASSET SOURCES</div>
          <h1>来源站点</h1>
          <p>PolyForge 用统一的来源适配器隔离不同网站。下载引擎、本地资产库与预览体验完全复用，接入新站点只需要编写一个 Provider。</p>
        </div>
      </div>
      <div class="state-box providers-loading">
        <span class="spinner"></span>
        <p>正在读取来源信息…</p>
      </div>
    </section>`;
  }

  let data;
  try {
    data = await api('/api/providers');
    ctx.state.providersData = data;
  } catch (err) {
    if (ctx.state.page !== 'providers') return;
    root.innerHTML = `
      <section class="providers-page page-enter">
        <div class="page-head"><div><div class="eyebrow">ASSET SOURCES</div><h1>来源站点</h1></div></div>
        <div class="state-box error-state">
          <div class="state-icon">${icon('alert', 28)}</div>
          <h3>无法读取来源信息</h3>
          <p>${esc(err?.message || '请求失败')}</p>
          <button class="btn ghost" id="providers-retry" type="button">${icon('refresh', 15)} 重试</button>
        </div>
      </section>`;
    root.onclick = (event) => {
      if (event.target.closest('#providers-retry')) renderProviders(root, ctx);
    };
    return;
  }

  if (ctx.state.page !== 'providers') return;
  const active = data.active || [];
  const roadmap = data.roadmap || [];

  const activeHtml = active.map((p) => {
    const pending = authPending(p);
    const kindText = p.kinds.includes('texture') && p.kinds.includes('model')
      ? '贴图 + 模型'
      : (p.kinds.includes('model') ? '3D 模型' : 'PBR 贴图');
    return `
    <div class="provider-hero" data-provider="${esc(p.id)}">
      <div class="provider-hero-main">
        <div class="provider-logo">${esc(p.short_name || p.name.slice(0, 2).toUpperCase())}</div>
        <div class="provider-info">
          <div class="provider-badges">
            ${pending
              ? `<span class="status-badge pending"><i></i>已接入 · 待配置凭证</span>`
              : `<span class="status-badge completed"><i></i>已接入 · 运行中</span>`}
            <span class="license-badge">${esc(p.license)}</span>
            <span class="license-badge">${esc(kindText)}</span>
          </div>
          <h2>${esc(p.name)}</h2>
          <p>${esc(p.description)}</p>
          ${p.requires_auth && p.auth_note ? `
            <div class="provider-auth-note">
              ${icon('key', 14)}
              <span>${esc(p.auth_note)}<button class="link-btn" data-goto-settings type="button">${pending ? '前往设置填写' : '管理凭证'}</button></span>
            </div>` : ''}
          <a class="text-link" href="${esc(p.homepage)}" target="_blank" rel="noopener">访问 ${esc(p.homepage.replace(/^https?:\/\//, '').replace(/\/$/, ''))} ${icon('external', 14)}</a>
        </div>
      </div>
      <div class="provider-hero-side">
        <div class="provider-numbers">
          <div><strong>${p.kinds.length}</strong><span>${esc(p.kinds.map((k) => k === 'model' ? '模型' : '贴图').join(' / '))}</span></div>
          <div><strong>${p.requires_auth ? (p.auth_configured ? '已配置' : '待配置') : '公开'}</strong><span>访问凭证</span></div>
          <div><strong>${esc(licenseShort(p.license))}</strong><span>素材许可</span></div>
        </div>
        <div class="provider-caps">
          ${(p.features || []).map((f) => `<div class="capability">${icon('check', 14)}<span>${esc(f)}</span></div>`).join('')}
        </div>
      </div>
    </div>`;
  }).join('');

  const roadmapHtml = roadmap.length
    ? roadmap.map((p) => `
    <div class="roadmap-card">
      <div class="roadmap-head">
        <div class="roadmap-icon">${icon(p.id === 'ambientcg' ? 'texture' : 'cube', 20)}</div>
        <span class="planned-badge">规划中</span>
      </div>
      <h3>${esc(p.name)}</h3>
      <div class="roadmap-meta">${esc(p.license)} · ${esc((p.kinds || []).join(' / '))}</div>
      <p>${esc(p.description)}</p>
      <div class="roadmap-note">${icon('info', 14)}<span>${esc(p.note)}</span></div>
      <a class="text-link subtle" href="${esc(p.homepage)}" target="_blank" rel="noopener">${esc(p.homepage.replace(/^https?:\/\//, '').replace(/\/$/, ''))} ${icon('external', 13)}</a>
    </div>`).join('')
    : `
    <div class="roadmap-card">
      <div class="roadmap-head">
        <div class="roadmap-icon">${icon('plug', 20)}</div>
        <span class="planned-badge">可扩展</span>
      </div>
      <h3>更多来源持续扩展中</h3>
      <div class="roadmap-meta">AssetProvider · 统一适配层</div>
      <p>Poly Haven、ambientCG、Poly Pizza、Sketchfab、CGBookcase、TextureCan、ShareTextures、Kenney 与 Smithsonian 3D 已接入。新增来源只需实现目录、文件清单与下载解析，即可自动复用 ZIP 解压、凭证注入、下载队列、本地资产库与预览。</p>
      <div class="roadmap-note">${icon('info', 14)}<span>支持公开 API、API Key / Token 授权、ZIP 包自动解压与按通道归档。</span></div>
    </div>`;

  root.innerHTML = `
  <section class="providers-page page-enter">
    <div class="page-head">
      <div>
        <div class="eyebrow">ASSET SOURCES</div>
        <h1>来源站点</h1>
        <p>PolyForge 用统一的来源适配器隔离不同网站。下载引擎、本地资产库与预览体验完全复用，接入新站点只需要编写一个 Provider。</p>
      </div>
      <div class="page-actions">
        <span class="count-pill"><i></i>${active.length} 个已接入</span>
        ${roadmap.length ? `<span class="count-pill muted">${roadmap.length} 个规划中</span>` : ''}
      </div>
    </div>

    ${activeHtml || `<div class="state-box"><h3>暂无已接入来源</h3></div>`}

    <div class="section-title-row">
      <div>
        <div class="eyebrow">UNIFIED PIPELINE</div>
        <h2>统一采集管线</h2>
      </div>
      <p>新来源接入后，自动获得以下全部能力，无需改动下载引擎与界面。</p>
    </div>
    <div class="pipeline">
      ${PIPELINE.map((step, idx) => `
        <div class="pipeline-step">
          <div class="pipeline-top"><span class="pipeline-num">${step.n}</span>${icon(step.icon, 20)}</div>
          <h3>${esc(step.title)}</h3>
          <p>${esc(step.desc)}</p>
        </div>
        ${idx < PIPELINE.length - 1 ? `<span class="pipeline-arrow" aria-hidden="true">${icon('chevronRight', 18)}</span>` : ''}`).join('')}
    </div>

    <div class="section-title-row">
      <div>
        <div class="eyebrow">EXTENSION CONTRACT</div>
        <h2>接入下一个站点</h2>
      </div>
      <p>在 <code>src/providers/</code> 下新增实现并注册到 <code>ProviderRegistry</code>，即可被工作台发现与调用。</p>
    </div>
    <div class="provider-ext-grid">
      <div class="roadmap-grid">${roadmapHtml}</div>
      <div class="code-card">
        <div class="code-card-head">
          <span class="code-dots"><i></i><i></i><i></i></span>
          <span class="code-file">src/providers/mod.rs</span>
          <button class="link-btn copy-btn" data-copy-target="provider-trait-code" type="button">${icon('library', 13)} 复制</button>
        </div>
        <pre class="code-block"><code id="provider-trait-code">${esc(TRAIT_SNIPPET)}</code></pre>
        <div class="code-card-foot">${icon('info', 14)} <span>目录缓存、下载队列、SQLite 索引、本地预览与来源页面均由公共层统一处理。</span></div>
      </div>
    </div>
  </section>`;

  root.onclick = async (event) => {
    if (event.target.closest('[data-goto-settings]')) {
      ctx.navigate('settings');
      return;
    }
    const copyBtn = event.target.closest('.copy-btn');
    if (!copyBtn) return;
    const code = document.getElementById(copyBtn.dataset.copyTarget);
    if (!code) return;
    try {
      await navigator.clipboard.writeText(code.textContent);
      toast('接口代码已复制到剪贴板', 'success');
    } catch {
      toast('复制失败，请手动选择文本复制', 'error');
    }
  };
}