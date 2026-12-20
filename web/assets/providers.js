import { api } from './api.js';
import { icon, esc, formatInt, toast } from './ui.js';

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
  { n: '01', icon: 'plug', title: '来源适配器', desc: '每个站点实现统一的 AssetProvider trait，把自有 API 映射为标准模型。' },
  { n: '02', icon: 'texture', title: '文件清单解析', desc: '标准化分辨率、贴图通道、模型格式与包含文件，计算体积与文件数。' },
  { n: '03', icon: 'download', title: '下载引擎', desc: '动态并发控制、Range 断点续传、失败重试、流式 MD5 校验与任务取消。' },
  { n: '04', icon: 'library', title: '归档与索引', desc: '暂存目录原子提交，写入离线元数据与封面，并登记到 SQLite 资产库。' },
  { n: '05', icon: 'sparkles', title: '本地工作台', desc: '检索配置、实时下载队列、本地库管理，以及 Three.js PBR 实时预览。' },
];

export async function renderProviders(root, ctx) {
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
  const catalog = ctx.state.overview?.catalog;

  const activeHtml = active.map((p) => `
    <div class="provider-hero">
      <div class="provider-hero-main">
        <div class="provider-logo">${esc(p.short_name || p.name.slice(0, 2).toUpperCase())}</div>
        <div class="provider-info">
          <div class="provider-badges">
            <span class="status-badge completed"><i></i>已接入 · 运行中</span>
            <span class="license-badge">${esc(p.license)}</span>
            <span class="license-badge">${p.kinds.map((k) => k === 'model' ? '3D 模型' : 'PBR 贴图').join(' / ')}</span>
          </div>
          <h2>${esc(p.name)}</h2>
          <p>${esc(p.description)}</p>
          <a class="text-link" href="${esc(p.homepage)}" target="_blank" rel="noopener">访问 ${esc(p.homepage.replace(/^https?:\/\//, '').replace(/\/$/, ''))} ${icon('external', 14)}</a>
        </div>
      </div>
      <div class="provider-hero-side">
        <div class="provider-numbers">
          <div><strong>${catalog ? formatInt(catalog.textures) : '—'}</strong><span>PBR 贴图</span></div>
          <div><strong>${catalog ? formatInt(catalog.models) : '—'}</strong><span>3D 模型</span></div>
          <div><strong>CC0</strong><span>开放版权</span></div>
        </div>
        <div class="provider-caps">
          ${(p.features || []).map((f) => `<div class="capability">${icon('check', 14)}<span>${esc(f)}</span></div>`).join('')}
        </div>
      </div>
    </div>`).join('');

  const roadmapHtml = roadmap.map((p) => `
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
    </div>`).join('');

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
        <span class="count-pill muted">${roadmap.length} 个规划中</span>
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