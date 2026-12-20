import { api } from './api.js';
import { icon, esc, formatBytes, formatInt, toast } from './ui.js';

const PROVIDER_NAMES = {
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

const TOOL_DOCS = [
  ['search_assets', '统一检索在线目录与本地资产库；支持关键词、来源、类型、分类、范围、分页与强制刷新'],
  ['search_library', '只检索已下载到本地的资产；返回分辨率、格式、大小与本地目录'],
  ['get_asset', '查看指定在线素材的完整元数据，以及本地资产库中已下载的副本'],
  ['get_asset_files', '查看素材可用的分辨率、文件分组、格式与文件大小'],
  ['get_library_asset', '查看本地资产的绝对路径、文件清单、MD5 与来源信息'],
  ['list_providers', '查看 9 个已接入来源、许可、凭证状态、缓存与本地资产数量'],
];

const ENDPOINTS = [
  ['GET / POST', '/api/search', '统一检索：q / scope / provider / kind / category / limit / page / refresh'],
  ['GET', '/api/assets/{provider}/{asset_id}', '在线素材详情 + 本地已有副本'],
  ['GET', '/api/assets/{provider}/{asset_id}/files', '文件清单：?kind=texture|model'],
  ['GET', '/api/local-assets/{id}', '本地资产详情：目录、文件清单与 MD5'],
  ['GET', '/api/providers', '已接入来源与凭证状态'],
  ['GET', '/api/external/manifest', '外部接入能力清单与 MCP 配置'],
];

let lastQuery = '';
let lastScope = 'all';
let lastKind = 'all';
let lastProvider = '';
let lastResponse = null;
let lastError = '';
let lastLoading = false;
let lastAutoTried = false;

export function renderExternal(root, ctx) {
  const origin = window.location.origin || 'http://127.0.0.1:8787';
  const mcpUrl = `${origin}/mcp`;
  const manifestUrl = `${origin}/api/external/manifest`;
  const mcpConfig = JSON.stringify(
    { mcpServers: { polyforge: { type: 'http', url: mcpUrl } } },
    null,
    2,
  );
  const curlExample = `curl "${origin}/api/search?q=brick%20wall&kind=texture&limit=5"`;
  const curlPostExample = `curl -X POST "${origin}/api/search" -H "Content-Type: application/json" -d '{"query":"wood floor","scope":"all","limit":5}'`;

  const providerOptions = Object.entries(PROVIDER_NAMES)
    .map(
      ([id, name]) =>
        `<option value="${id}" ${lastProvider === id ? 'selected' : ''}>${esc(name)}</option>`,
    )
    .join('');

  const endpointRows = ENDPOINTS.map(
    ([method, path, desc]) => `
      <div class="external-endpoint">
        <span class="external-method">${esc(method)}</span>
        <code>${esc(path)}</code>
        <span>${esc(desc)}</span>
      </div>`,
  ).join('');

  const toolRows = TOOL_DOCS.map(
    ([name, desc]) => `
      <div class="external-tool">
        <code>${esc(name)}</code>
        <span>${esc(desc)}</span>
      </div>`,
  ).join('');

  root.innerHTML = `
  <section class="external-page page-enter">
    <div class="page-head">
      <div>
        <div class="eyebrow">EXTERNAL RETRIEVAL · MCP &amp; REST</div>
        <h1>外部接入</h1>
        <p>把 PolyForge 的九个来源目录与本地资产库开放给豆包、大模型、Agent 或其他程序检索。入口只读、本地优先，不暴露下载、删除、设置与迁移能力。</p>
      </div>
      <span class="status-badge completed external-ready"><i></i>只读检索入口在线</span>
    </div>

    <div class="external-hero">
      <div class="external-hero-copy">
        <span class="external-kicker">${icon('sparkles', 14)} MCP 单端点 · Streamable HTTP · 只读</span>
        <h2>让外部程序直接检索九站素材与本地资产库</h2>
        <p>支持 Streamable HTTP 的 MCP 客户端可直接添加下面的单端点；其他程序或脚本可调用 REST 接口。查询默认读取本地目录缓存，不触发来源站点的慢速刷新。</p>
        <div class="external-endpoint-box">
          <span>MCP 地址</span>
          <code>${esc(mcpUrl)}</code>
          <button class="btn primary small copy-btn" type="button" data-copy="${esc(mcpUrl)}">${icon('copy', 14)} 复制</button>
        </div>
        <div class="external-chips">
          <span class="external-chip">6 个只读工具</span>
          <span class="external-chip">9 个来源 + 本地库</span>
          <span class="external-chip">只读接口支持 CORS</span>
          <span class="external-chip">本机无需令牌</span>
        </div>
      </div>
      <div class="external-hero-side">
        <div class="external-stat"><span>MCP 传输</span><strong>Streamable HTTP</strong></div>
        <div class="external-stat"><span>REST 基础地址</span><code>${esc(origin)}</code></div>
        <div class="external-stat"><span>能力清单</span><code>/api/external/manifest</code></div>
        <a class="btn ghost small external-manifest-link" href="/api/external/manifest" target="_blank" rel="noopener">${icon('external', 14)} 查看能力清单 JSON</a>
      </div>
    </div>

    <div class="external-grid">
      <div class="settings-card external-mcp-card">
        <div class="settings-card-head">
          <div class="settings-icon">${icon('cpu', 20)}</div>
          <div>
            <h3>MCP 接入 <small>推荐给豆包 / 大模型 / Agent</small></h3>
            <p>无状态 JSON-RPC 端点，支持 initialize、tools/list、tools/call 与标准通知；一次请求返回 JSON 结果，无需保持 SSE 连接。</p>
          </div>
        </div>
        <div class="code-card external-code-card">
          <div class="code-card-head">
            <span class="code-dots"><i></i><i></i><i></i></span>
            <span class="code-file">mcp.json · Streamable HTTP 配置示例</span>
            <button class="btn ghost small copy-btn" type="button" data-copy="${esc(mcpConfig)}">${icon('copy', 13)} 复制配置</button>
          </div>
          <pre class="code-block"><code>${esc(mcpConfig)}</code></pre>
          <div class="code-card-foot">${icon('info', 14)}<span>把 <code>url</code> 填入客户端的 MCP 配置即可。仅支持本地 stdio 的客户端，可通过支持 Streamable HTTP 的 MCP 网关转发此地址。</span></div>
        </div>
        <div class="external-tool-list">${toolRows}</div>
        <div class="external-mini-note">${icon('info', 14)}<span>中文需求建议先由模型转成英文关键词（如 砖墙 → brick wall、木地板 → wood floor）；所有 MCP 工具只读，不会创建下载任务。</span></div>
      </div>

      <div class="settings-card external-rest-card">
        <div class="settings-card-head">
          <div class="settings-icon amber">${icon('plug', 20)}</div>
          <div>
            <h3>REST API <small>任意程序 / 脚本</small></h3>
            <p>只读检索接口位于 <code>/api/*</code>，返回 UTF-8 JSON；只读入口带 CORS 响应头，浏览器端程序也可直接调用。</p>
          </div>
        </div>
        <div class="external-endpoints">${endpointRows}</div>
        <div class="code-card external-code-card">
          <div class="code-card-head">
            <span class="code-dots"><i></i><i></i><i></i></span>
            <span class="code-file">curl · 检索示例</span>
            <button class="btn ghost small copy-btn" type="button" data-copy="${esc(curlExample)}">${icon('copy', 13)} 复制</button>
          </div>
          <pre class="code-block"><code>${esc(curlExample)}</code></pre>
          <div class="code-card-head external-code-subhead">
            <span class="code-file">curl · POST JSON（更便于程序与中文关键词）</span>
            <button class="btn ghost small copy-btn" type="button" data-copy="${esc(curlPostExample)}">${icon('copy', 13)} 复制</button>
          </div>
          <pre class="code-block"><code>${esc(curlPostExample)}</code></pre>
          <div class="code-card-foot">${icon('info', 14)}<span>GET 参数：q、scope（all / catalog / library）、provider（可逗号分隔）、kind（all / texture / model）、category、limit（1–100）、page、refresh。POST 使用同名字段 JSON，q 可写作 query。</span></div>
        </div>
      </div>
    </div>

    <div class="settings-card external-test-card">
      <div class="settings-card-head">
        <div class="settings-icon">${icon('search', 20)}</div>
        <div>
          <h3>在线检索测试</h3>
          <p>直接调用 <code>/api/search</code>，查看外部程序将拿到的真实结果。默认只读取本地目录缓存，不访问来源站点。</p>
        </div>
      </div>
      <form id="external-test-form" class="external-test-form">
        <label class="external-q">
          <span>关键词</span>
          <input class="input" id="external-q" type="search" value="${esc(lastQuery)}" placeholder="例如 brick wall / wood floor / chair / 砖墙" autocomplete="off" spellcheck="false">
        </label>
        <label>
          <span>范围</span>
          <select class="select" id="external-scope">
            <option value="all" ${lastScope === 'all' ? 'selected' : ''}>全部（在线 + 本地）</option>
            <option value="catalog" ${lastScope === 'catalog' ? 'selected' : ''}>仅在线目录</option>
            <option value="library" ${lastScope === 'library' ? 'selected' : ''}>仅本地资产库</option>
          </select>
        </label>
        <label>
          <span>类型</span>
          <select class="select" id="external-kind">
            <option value="all" ${lastKind === 'all' ? 'selected' : ''}>全部类型</option>
            <option value="texture" ${lastKind === 'texture' ? 'selected' : ''}>PBR 贴图</option>
            <option value="model" ${lastKind === 'model' ? 'selected' : ''}>3D 模型</option>
          </select>
        </label>
        <label>
          <span>来源</span>
          <select class="select" id="external-provider">
            <option value="">全部来源</option>
            ${providerOptions}
          </select>
        </label>
        <button class="btn primary" id="external-submit" type="submit">${icon('search', 15)} 检索</button>
      </form>
      <div class="external-examples">
        <span>快速试试：</span>
        <button type="button" data-ext-example="brick wall">brick wall</button>
        <button type="button" data-ext-example="wood floor">wood floor</button>
        <button type="button" data-ext-example="chair">chair</button>
        <button type="button" data-ext-example="rock">rock</button>
      </div>
      <div id="external-test-results" class="external-test-results"></div>
    </div>

    <div class="external-callout">
      <div class="settings-card-head">
        <div class="settings-icon">${icon('shield', 20)}</div>
        <div>
          <h3>只读边界与访问安全</h3>
          <p>对外入口只做检索，不提供写入能力；管理接口仍只供内嵌工作台同源访问。</p>
        </div>
      </div>
      <div class="external-callout-grid">
        <div>${icon('check', 14)}<span><strong>只读接口</strong>仅 <code>/api/search</code>、<code>/api/assets/*</code>、<code>/api/local-assets/*</code>、<code>/api/providers</code>、<code>/api/external/manifest</code> 与 <code>/mcp</code> 对外开放并带 CORS 头；下载、删除、设置、迁移接口不在此列。</span></div>
        <div>${icon('check', 14)}<span><strong>本机优先</strong>服务默认仅监听 <code>127.0.0.1</code>，本机的豆包、桌面应用与脚本可直接访问；云端正向调用需要网络可达。</span></div>
        <div>${icon('alert', 14)}<span><strong>不要直接暴露公网</strong>若改为 <code>--host 0.0.0.0</code>，内嵌管理接口也会随监听地址暴露；请通过反向代理限制访问来源并增加鉴权。</span></div>
        <div>${icon('info', 14)}<span><strong>缓存与刷新</strong>检索默认读取本地目录缓存；需要最新目录时使用 <code>refresh=true</code>，或先在工作台 / 设置页刷新目录。未缓存的来源会在结果中给出提示。</span></div>
      </div>
    </div>
  </section>`;

  root.onclick = (event) => {
    const copyBtn = event.target.closest('[data-copy]');
    if (copyBtn) {
      copyText(copyBtn.dataset.copy || '');
      return;
    }
    const example = event.target.closest('[data-ext-example]');
    if (example) {
      const input = root.querySelector('#external-q');
      if (input) input.value = example.dataset.extExample || '';
      runSearch(root, ctx);
    }
  };
  root.onsubmit = (event) => {
    if (event.target && event.target.id === 'external-test-form') {
      event.preventDefault();
      runSearch(root, ctx);
    }
  };

  if (lastResponse || lastError) {
    updateResults(root);
  } else if (!lastLoading && !lastAutoTried) {
    lastAutoTried = true;
    runSearch(root, ctx, true);
  }
}

async function copyText(text) {
  if (!text) return;
  try {
    if (navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(text);
    } else {
      const area = document.createElement('textarea');
      area.value = text;
      area.style.position = 'fixed';
      area.style.opacity = '0';
      document.body.appendChild(area);
      area.select();
      document.execCommand('copy');
      area.remove();
    }
    toast('已复制到剪贴板', 'success');
  } catch {
    toast('复制失败，请手动选择文本复制', 'error');
  }
}

function resultsHtml() {
  if (lastLoading) {
    return `<div class="state-box external-state"><span class="spinner"></span><p>正在调用 /api/search…</p></div>`;
  }
  if (lastError) {
    return `<div class="state-box error-state external-state">
      <div class="state-icon">${icon('alert', 24)}</div>
      <h3>检索失败</h3>
      <p>${esc(lastError)}</p>
    </div>`;
  }
  if (!lastResponse) {
    return `<div class="external-empty">${icon('search', 22)}<p>输入关键词后点击检索，这里会显示外部程序将收到的 JSON 结果摘要。</p></div>`;
  }

  const r = lastResponse;
  const warnings = (r.warnings || [])
    .map((w) => `<div class="external-warning">${icon('alert', 14)}<span>${esc(w)}</span></div>`)
    .join('');
  const rows = (r.results || [])
    .map((item) => {
      const isLocal = item.source === 'library';
      const sourceLabel = isLocal ? '本地资产库' : '在线目录';
      const providerName = PROVIDER_NAMES[item.provider] || item.provider;
      const kindLabel = item.kind === 'model' ? '3D 模型' : 'PBR 贴图';
      const meta = [];
      if (item.resolution) meta.push(String(item.resolution).toUpperCase());
      if (item.format) meta.push(String(item.format).toUpperCase());
      if (item.size_bytes) meta.push(formatBytes(item.size_bytes));
      if (item.file_count) meta.push(`${formatInt(item.file_count)} 个文件`);
      const tags = (item.tags || [])
        .slice(0, 5)
        .map((tag) => `<span>${esc(tag)}</span>`)
        .join('');
      const description = item.description ? `<p>${esc(item.description)}</p>` : '';
      return `<article class="external-result">
        <div class="external-result-head">
          <span class="external-source ${isLocal ? 'local' : ''}">${sourceLabel}</span>
          <strong>${esc(item.name || item.id)}</strong>
          <span class="external-result-kind">${kindLabel} · ${esc(providerName)}</span>
          ${item.in_library && !isLocal ? '<span class="external-badge-local">本地已有</span>' : ''}
          ${meta.length ? `<span class="external-result-meta">${esc(meta.join(' · '))}</span>` : ''}
        </div>
        <div class="external-result-body">
          ${description}
          <div class="external-result-foot">
            <code>${esc(item.detail_url || '')}</code>
            ${tags ? `<div class="external-result-tags">${tags}</div>` : ''}
          </div>
        </div>
      </article>`;
    })
    .join('');

  if (!rows) {
    return `${warnings}<div class="external-empty">${icon('info', 22)}<p>没有找到匹配的素材。可以尝试更宽泛的英文关键词、切换检索范围，或先刷新目录缓存。</p></div>`;
  }
  return `
    <div class="external-result-summary">
      <span>共 <strong>${formatInt(r.total)}</strong> 条（在线目录 ${formatInt(r.counts?.catalog || 0)} · 本地库 ${formatInt(r.counts?.library || 0)}），当前显示 ${formatInt(r.returned)} 条</span>
      <span class="external-result-summary-meta">scope=${esc(r.scope)} · kind=${esc(r.kind)} · page=${esc(r.page)} · limit=${esc(r.limit)}${r.stale ? ' · 缓存已过期' : ''}</span>
    </div>
    ${warnings}
    <div class="external-result-list">${rows}</div>`;
}

function updateResults(root) {
  const box = root.querySelector('#external-test-results');
  if (box) box.innerHTML = resultsHtml();
}

async function runSearch(root, ctx, silent = false) {
  if (lastLoading) return;
  lastQuery = (root.querySelector('#external-q')?.value || '').trim();
  lastScope = root.querySelector('#external-scope')?.value || 'all';
  lastKind = root.querySelector('#external-kind')?.value || 'all';
  lastProvider = root.querySelector('#external-provider')?.value || '';

  const params = new URLSearchParams();
  if (lastQuery) params.set('q', lastQuery);
  params.set('scope', lastScope);
  params.set('kind', lastKind);
  if (lastProvider) params.set('provider', lastProvider);
  params.set('limit', '8');
  params.set('page', '1');

  lastLoading = true;
  lastError = '';
  if (!silent) updateResults(root);
  const submit = root.querySelector('#external-submit');
  if (submit) {
    submit.disabled = true;
    submit.classList.add('is-loading');
  }

  try {
    const res = await api(`/api/search?${params.toString()}`);
    lastResponse = res;
  } catch (err) {
    lastError = err?.message || '检索请求失败';
  } finally {
    lastLoading = false;
    if (ctx.state.page === 'external') updateResults(root);
    const btn = root.querySelector('#external-submit');
    if (btn) {
      btn.disabled = false;
      btn.classList.remove('is-loading');
    }
  }
}