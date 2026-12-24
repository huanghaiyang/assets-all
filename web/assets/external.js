import { api } from './api.js';
import { icon, esc, formatBytes, formatInt, formatDate, timeAgo, toast, openModal, confirmDialog } from './ui.js';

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

const CALLER_HEADER = 'X-PolyForge-Caller';
const WORKBENCH_CALLER = 'polyforge-workbench';
const UNDECLARED_CALLER = '（未声明调用方）';
const CALLS_LIMIT = 100;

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

let lastCalls = null;
let lastCallsError = '';
let callsLoading = false;
let callsSeq = 0;
let callFilterCaller = '';
let callFilterTransport = '';

let lastCallsRevision = null;
let callsEventRevision = null;
let callsPanelVisible = false;
let callsDirty = false;
let callsStream = null;
let callsStreamOpen = false;
let callsStreamRetry = null;
let callsAutoTimer = null;
let liveObserver = null;
let liveVisibilityHandler = null;
let liveDisposed = false;

export function renderExternal(root, ctx) {
  const origin = window.location.origin || 'http://127.0.0.1:8787';
  const mcpUrl = `${origin}/mcp`;
  const mcpConfig = JSON.stringify(
    {
      mcpServers: {
        polyforge: {
          type: 'http',
          url: mcpUrl,
          headers: { [CALLER_HEADER]: 'doubao' },
        },
      },
    },
    null,
    2,
  );
  const curlExample = `curl -H "${CALLER_HEADER}: my-script" "${origin}/api/search?q=brick%20wall&kind=texture&limit=5"`;
  const curlPostExample = [
    `curl -X POST "${origin}/api/search"`,
    '  -H "Content-Type: application/json"',
    `  -H "${CALLER_HEADER}: my-script"`,
    `  -d '{"query":"wood floor","scope":"all","limit":5}'`,
  ].join(' \\\n');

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
        <p>把 PolyForge 的九个来源目录与本地资产库开放给豆包、大模型、Agent 或其他程序检索。入口只读、本地优先，所有调用必须携带调用方身份头并写入调用记录。</p>
      </div>
      <span class="status-badge completed external-ready"><i></i>只读检索入口在线</span>
    </div>

    <div class="external-hero">
      <div class="external-hero-copy">
        <span class="external-kicker">${icon('sparkles', 14)} MCP 单端点 · Streamable HTTP · 调用方身份必填</span>
        <h2>让外部程序直接检索九站素材与本地资产库</h2>
        <p>支持 Streamable HTTP 的 MCP 客户端可直接添加下面的单端点；其他程序或脚本可调用 REST 接口。请求必须通过 <code>${CALLER_HEADER}</code> 声明调用方是谁；查询默认读取本地目录缓存，不触发来源站点的慢速刷新。</p>
        <div class="external-endpoint-box">
          <span>MCP 地址</span>
          <code>${esc(mcpUrl)}</code>
          <button class="btn primary small copy-btn" type="button" data-copy="${esc(mcpUrl)}">${icon('copy', 14)} 复制</button>
        </div>
        <div class="external-chips">
          <span class="external-chip">6 个只读工具</span>
          <span class="external-chip">9 个来源 + 本地库</span>
          <span class="external-chip">只读接口支持 CORS</span>
          <span class="external-chip">调用方身份必填</span>
          <span class="external-chip">调用全程留痕</span>
        </div>
      </div>
      <div class="external-hero-side">
        <div class="external-stat"><span>MCP 传输</span><strong>Streamable HTTP</strong></div>
        <div class="external-stat"><span>调用方身份头</span><code>${CALLER_HEADER}</code></div>
        <div class="external-stat"><span>REST 基础地址</span><code>${esc(origin)}</code></div>
        <button class="btn ghost small external-manifest-link" id="external-manifest-btn" type="button">${icon('external', 14)} 查看能力清单 JSON</button>
      </div>
    </div>

    <div class="external-identity">
      <div class="external-identity-icon">${icon('shield', 22)}</div>
      <div class="external-identity-copy">
        <h3>调用方身份必填 <small>所有 REST 与 MCP 请求</small></h3>
        <p>调用任何外部接口前，必须在 HTTP 请求头携带 <code>${CALLER_HEADER}</code> 明确声明调用方是谁（ASCII 名称，1–64 个字符，例如 <code>doubao</code>、<code>claude-code</code>、<code>my-script</code>）。缺失、空白或非法将返回 HTTP 400（MCP 返回 JSON-RPC 错误），并同样记入调用记录；浏览器 CORS 预检 <code>OPTIONS</code> 除外。</p>
      </div>
      <div class="external-identity-code">
        <code>${CALLER_HEADER}: doubao</code>
        <button class="btn primary small copy-btn" type="button" data-copy="${CALLER_HEADER}: doubao">${icon('copy', 14)} 复制示例</button>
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
          <div class="code-card-foot">${icon('info', 14)}<span>把 <code>url</code> 与 <code>headers</code> 填入客户端配置即可；<code>${CALLER_HEADER}</code> 必须保留并改成调用方自己的名字（例如 <code>doubao</code>、<code>claude-code</code>）。仅支持本地 stdio 的客户端，可通过支持 Streamable HTTP 的 MCP 网关转发此地址并附加请求头。</span></div>
        </div>
        <div class="external-tool-list">${toolRows}</div>
        <div class="external-mini-note">${icon('info', 14)}<span>中文需求建议先由模型转成英文关键词（如 砖墙 → brick wall、木地板 → wood floor）；所有 MCP 工具只读，不会创建下载任务。</span></div>
      </div>

      <div class="settings-card external-rest-card">
        <div class="settings-card-head">
          <div class="settings-icon amber">${icon('plug', 20)}</div>
          <div>
            <h3>REST API <small>任意程序 / 脚本</small></h3>
            <p>只读检索接口位于 <code>/api/*</code>，返回 UTF-8 JSON；只读入口带 CORS 响应头，浏览器端程序也可直接调用，但必须携带 <code>${CALLER_HEADER}</code>。</p>
          </div>
        </div>
        <div class="external-endpoints">${endpointRows}</div>
        <div class="external-mini-note">${icon('shield', 14)}<span>以上端点（包括 <code>/api/external/manifest</code> 与 <code>/mcp</code>）都强制校验调用方身份头；缺少身份头返回 HTTP 400，不会返回任何检索数据。</span></div>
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
          <div class="code-card-foot">${icon('info', 14)}<span>GET 参数：q、scope（all / catalog / library）、provider（可逗号分隔）、kind（all / texture / model）、category、limit（1–100）、page、refresh。POST 使用同名字段 JSON，q 可写作 query；请把示例中的 <code>${CALLER_HEADER}</code> 值替换成真实调用方名称。</span></div>
        </div>
      </div>
    </div>

    <div class="settings-card external-test-card">
      <div class="settings-card-head">
        <div class="settings-icon">${icon('search', 20)}</div>
        <div>
          <h3>在线检索测试</h3>
          <p>以调用方 <code>${WORKBENCH_CALLER}</code> 身份直接调用 <code>/api/search</code>，查看外部程序将拿到的真实结果；本次请求会同步出现在下方调用记录中。默认只读取本地目录缓存，不访问来源站点。</p>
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

    <div class="settings-card external-calls-card">
      <div class="settings-card-head external-calls-head">
        <div class="settings-icon amber">${icon('clock', 20)}</div>
        <div>
          <h3>外部调用记录 <small>每次调用都留痕 · 查看时自动刷新</small></h3>
          <p>所有 REST 与 MCP 调用都会记录调用方身份、操作、状态码、耗时、结果数与错误；缺失身份的请求会被拒绝并记为“${UNDECLARED_CALLER}”。最多保留最近 5,000 条，支持按通道与调用方筛选；当您正在查看此卡片时，新调用会自动刷新列表。</p>
        </div>
        <div class="external-calls-actions">
          <span class="external-calls-live" id="external-calls-live" data-mode="idle" title="仅当您正在查看外部调用记录时，监听新调用并自动刷新"><i></i><span>查看时自动刷新</span></span>
          <button class="btn ghost small" id="external-calls-refresh" type="button">${icon('refresh', 14)} 刷新</button>
          <button class="btn ghost small" id="external-calls-clear" type="button">${icon('trash', 14)} 清空记录</button>
        </div>
      </div>
      <div id="external-calls-body" class="external-calls-body"></div>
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
        <div>${icon('shield', 14)}<span><strong>调用方身份必填</strong>所有外部 REST 与 MCP 请求必须携带 <code>${CALLER_HEADER}</code>；缺失、空白或非法返回 HTTP 400（MCP 为 JSON-RPC 错误），浏览器预检 <code>OPTIONS</code> 除外。</span></div>
        <div>${icon('clock', 14)}<span><strong>调用记录</strong>每次调用（含被拒请求与 MCP 工具调用）写入本机 SQLite 的 <code>external_calls</code> 表，记录调用方、通道、路径/操作、查询、状态、耗时、结果数与错误；工作台可查看、筛选与清空。</span></div>
        <div>${icon('check', 14)}<span><strong>本机优先</strong>服务默认仅监听 <code>127.0.0.1</code>，本机的豆包、桌面应用与脚本可直接访问；云端正向调用需要网络可达。</span></div>
        <div>${icon('alert', 14)}<span><strong>不要直接暴露公网</strong>身份头是自报名称而非令牌；若改为 <code>--host 0.0.0.0</code>，内嵌管理接口也会随监听地址暴露，请通过反向代理限制访问来源并增加鉴权。</span></div>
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
    if (event.target.closest('#external-manifest-btn')) {
      openManifest(root, ctx);
      return;
    }
    if (event.target.closest('#external-calls-refresh')) {
      loadCalls(root, ctx);
      return;
    }
    if (event.target.closest('#external-calls-clear')) {
      clearCalls(root, ctx);
      return;
    }
    if (event.target.closest('[data-calls-retry]')) {
      loadCalls(root, ctx);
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
  root.onchange = (event) => {
    if (event.target?.id === 'external-call-transport') {
      callFilterTransport = event.target.value || '';
      loadCalls(root, ctx);
    } else if (event.target?.id === 'external-call-caller') {
      callFilterCaller = event.target.value || '';
      loadCalls(root, ctx);
    }
  };

  updateCalls(root);
  loadCalls(root, ctx);
  if (lastResponse || lastError) {
    updateResults(root);
  } else if (!lastLoading && !lastAutoTried) {
    lastAutoTried = true;
    runSearch(root, ctx, true);
  }
  return initCallsLiveUpdates(root, ctx);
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

async function openManifest(root, ctx) {
  try {
    const data = await api('/api/external/manifest', {
      headers: { [CALLER_HEADER]: WORKBENCH_CALLER },
    });
    openModal({
      title: '外部接入能力清单',
      className: 'external-manifest-modal',
      body: `<p class="external-manifest-lead">以下为 <code>/api/external/manifest</code> 实时返回；本次查看同样以调用方 <code>${WORKBENCH_CALLER}</code> 记入调用记录。</p>
        <pre class="code-block external-manifest-json"><code>${esc(JSON.stringify(data, null, 2))}</code></pre>`,
      actions: [{ label: '关闭', kind: 'ghost' }],
    });
    toast('已加载能力清单', 'success');
  } catch (err) {
    toast(err?.message || '加载能力清单失败', 'error');
  }
  loadCalls(root, ctx);
}

function clearCalls(root, ctx) {
  const total = Number(lastCalls?.stats?.total) || 0;
  confirmDialog({
    title: '清空外部调用记录',
    body: `<p>将删除本机 SQLite 中的全部 <strong>${formatInt(total)}</strong> 条外部调用记录，历史调用方与调用明细不可恢复。</p>
      <p class="confirm-warn">${icon('alert', 14)} 此操作只清空调用记录，不会影响本地资产库、下载任务或 MCP / REST 服务。</p>`,
    confirmLabel: '清空记录',
    danger: true,
    onConfirm: async () => {
      const res = await api('/api/external/calls', { method: 'DELETE' });
      callFilterCaller = '';
      callFilterTransport = '';
      lastCalls = null;
      lastCallsRevision = null;
      toast(`已清空 ${formatInt(res?.deleted || 0)} 条调用记录`, 'success');
      await loadCalls(root, ctx);
    },
  });
}

function truncateText(text, max = 72) {
  const value = String(text ?? '');
  return value.length > max ? `${value.slice(0, max - 1)}…` : value;
}

function resultsHtml() {
  if (lastLoading) {
    return `<div class="state-box external-state"><span class="spinner"></span><p>正在以 ${WORKBENCH_CALLER} 身份调用 /api/search…</p></div>`;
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
    const res = await api(`/api/search?${params.toString()}`, {
      headers: { [CALLER_HEADER]: WORKBENCH_CALLER },
    });
    lastResponse = res;
  } catch (err) {
    lastError = err?.message || '检索请求失败';
  } finally {
    lastLoading = false;
    if (ctx.state.page === 'external') {
      updateResults(root);
      loadCalls(root, ctx);
    }
    const btn = root.querySelector('#external-submit');
    if (btn) {
      btn.disabled = false;
      btn.classList.remove('is-loading');
    }
  }
}

function callsHtml() {
  if (callsLoading && !lastCalls) {
    return `<div class="state-box external-state external-calls-state"><span class="spinner"></span><p>正在加载外部调用记录…</p></div>`;
  }
  if (lastCallsError) {
    return `<div class="state-box error-state external-state external-calls-state">
      <div class="state-icon">${icon('alert', 24)}</div>
      <h3>调用记录加载失败</h3>
      <p>${esc(lastCallsError)}</p>
      <button class="btn ghost small" type="button" data-calls-retry>${icon('refresh', 14)} 重试</button>
    </div>`;
  }
  if (!lastCalls) {
    return `<div class="external-empty external-calls-empty">${icon('clock', 22)}<p>暂无外部调用记录。通过上方检索测试或外部程序发起一次带 ${CALLER_HEADER} 的请求后，这里会展示调用方与结果明细。</p></div>`;
  }

  const stats = lastCalls.stats || {};
  const callers = stats.callers || [];
  const calls = lastCalls.calls || [];
  const total = Number(stats.total) || 0;
  const retention = Number(lastCalls.retention) || 5000;

  const hasSelectedCaller = callers.some((item) => item.caller === callFilterCaller);
  const extraCallerOption =
    callFilterCaller && !hasSelectedCaller
      ? `<option value="${esc(callFilterCaller)}" selected>${esc(callFilterCaller)}</option>`
      : '';
  const callerOptions = [
    `<option value="" ${callFilterCaller ? '' : 'selected'}>全部调用方（${formatInt(stats.caller_count || 0)}）</option>`,
    extraCallerOption,
    ...callers.map(
      (item) =>
        `<option value="${esc(item.caller)}" ${callFilterCaller === item.caller ? 'selected' : ''}>${esc(item.caller)} · ${formatInt(item.count)} 次</option>`,
    ),
  ].join('');

  const statsHtml = `
    <div class="external-call-stats">
      <div class="external-call-stat"><span>总调用</span><strong>${formatInt(total)}</strong></div>
      <div class="external-call-stat ok"><span>成功</span><strong>${formatInt(stats.ok || 0)}</strong></div>
      <div class="external-call-stat fail"><span>失败</span><strong>${formatInt(stats.failed || 0)}</strong></div>
      <div class="external-call-stat"><span>调用方</span><strong>${formatInt(stats.caller_count || 0)}</strong></div>
      <div class="external-call-stat"><span>REST / MCP</span><strong>${formatInt(stats.rest_calls || 0)} / ${formatInt(stats.mcp_calls || 0)}</strong></div>
    </div>`;

  const toolbarHtml = `
    <div class="external-calls-toolbar">
      ${statsHtml}
      <div class="external-calls-filters">
        <select class="select" id="external-call-transport" aria-label="按通道筛选">
          <option value="" ${callFilterTransport ? '' : 'selected'}>全部通道</option>
          <option value="rest" ${callFilterTransport === 'rest' ? 'selected' : ''}>仅 REST</option>
          <option value="mcp" ${callFilterTransport === 'mcp' ? 'selected' : ''}>仅 MCP</option>
        </select>
        <select class="select" id="external-call-caller" aria-label="按调用方筛选">
          ${callerOptions}
        </select>
        <span class="external-calls-updating">${callsLoading ? '同步中…' : `显示 ${formatInt(calls.length)} 条 · 保留上限 ${formatInt(retention)} 条`}</span>
      </div>
    </div>`;

  if (!calls.length) {
    const filtered = callFilterCaller || callFilterTransport;
    const emptyHtml = `<div class="external-empty external-calls-empty">${icon('clock', 22)}<p>${
      filtered
        ? '当前筛选条件下没有调用记录。可以切换调用方或通道筛选，或清空筛选查看全部记录。'
        : `暂无外部调用记录。通过上方检索测试或外部程序发起一次带 ${CALLER_HEADER} 的请求后，这里会展示调用方与结果明细。`
    }</p></div>`;
    return `${toolbarHtml}${emptyHtml}`;
  }

  const rows = calls
    .map((call) => {
      const caller = call.caller || UNDECLARED_CALLER;
      const isUndeclared = caller === UNDECLARED_CALLER || isUndeclaredCaller(caller);
      const transport = call.transport === 'mcp' ? 'mcp' : 'rest';
      const statusLabel = call.ok ? String(call.status) : `${call.status} · 失败`;
      const reqPath = `${call.method} ${call.path}${call.query ? `?${call.query}` : ''}`;
      const countHtml =
        call.result_count !== null && call.result_count !== undefined
          ? `<span class="external-call-count">${formatInt(call.result_count)} 条</span>`
          : '';
      const errorHtml = call.error
        ? `<span class="external-call-error" title="${esc(call.error)}">${esc(truncateText(call.error, 70))}</span>`
        : '';
      const resultHtml = countHtml || errorHtml ? `${countHtml}${errorHtml}` : '<span class="external-call-muted">—</span>';
      const uaHtml = call.user_agent
        ? `<span title="${esc(call.user_agent)}">${esc(truncateText(call.user_agent, 30))}</span>`
        : '<span class="external-call-muted">—</span>';
      return `<tr>
        <td class="external-call-time"><span>${esc(formatDate(call.ts))}</span><em>${esc(timeAgo(call.ts))}</em></td>
        <td><span class="external-caller-badge ${isUndeclared ? 'missing' : ''}" title="${esc(caller)}">${esc(caller)}</span></td>
        <td><span class="external-transport ${transport}">${transport === 'mcp' ? 'MCP' : 'REST'}</span></td>
        <td>
          <div class="external-call-req">
            <strong>${esc(call.action || call.method)}</strong>
            <code title="${esc(reqPath)}">${esc(reqPath)}</code>
          </div>
        </td>
        <td><span class="external-call-status ${call.ok ? 'ok' : 'fail'}"><i></i>${esc(statusLabel)}</span></td>
        <td class="external-call-duration">${formatInt(call.duration_ms)} ms</td>
        <td class="external-call-result">${resultHtml}</td>
        <td class="external-call-ua">${uaHtml}</td>
      </tr>`;
    })
    .join('');

  return `${toolbarHtml}
    <div class="external-calls-table-wrap">
      <table class="external-calls-table">
        <thead>
          <tr>
            <th>时间</th>
            <th>调用方</th>
            <th>通道</th>
            <th>请求</th>
            <th>状态</th>
            <th>耗时</th>
            <th>结果 / 错误</th>
            <th>客户端</th>
          </tr>
        </thead>
        <tbody>${rows}</tbody>
      </table>
    </div>`;
}

function isUndeclaredCaller(caller) {
  return String(caller).includes('未声明调用方');
}

function updateCalls(root) {
  const box = root.querySelector('#external-calls-body');
  if (box) box.innerHTML = callsHtml();
}

async function loadCalls(root, ctx, options = {}) {
  const silent = Boolean(options?.silent);
  const auto = Boolean(options?.auto);
  if (!auto && callsAutoTimer) {
    clearTimeout(callsAutoTimer);
    callsAutoTimer = null;
  }
  const seq = ++callsSeq;
  callsLoading = true;
  if (!silent) {
    if (!lastCalls) updateCalls(root);
    else if (ctx?.state?.page === 'external') updateCalls(root);
  }

  const params = new URLSearchParams();
  params.set('limit', String(CALLS_LIMIT));
  if (callFilterTransport) params.set('transport', callFilterTransport);
  if (callFilterCaller) params.set('caller', callFilterCaller);

  try {
    const res = await api(`/api/external/calls?${params.toString()}`);
    if (seq !== callsSeq) return;
    lastCalls = res;
    const revision = Number(res?.revision);
    if (Number.isFinite(revision)) lastCallsRevision = revision;
    lastCallsError = '';
    if (
      lastCallsRevision !== null &&
      callsEventRevision !== null &&
      callsEventRevision <= lastCallsRevision
    ) {
      callsDirty = false;
    }
  } catch (err) {
    if (seq !== callsSeq) return;
    // A silent background refresh must not replace a working table with an
    // error state on a transient failure; a later call or reconnect retries.
    if (!(silent && lastCalls)) {
      lastCallsError = err?.message || '调用记录加载失败';
    }
  } finally {
    if (seq === callsSeq) {
      callsLoading = false;
      if (ctx?.state?.page === 'external') {
        updateCalls(root);
        flushCallsAfterLoad(root, ctx);
      }
    }
  }
}

function flushCallsAfterLoad(root, ctx) {
  if (liveDisposed || !callsDirty) return;
  if (ctx?.state?.page !== 'external' || document.hidden || !callsPanelVisible) return;
  if (
    !lastCallsError &&
    lastCallsRevision !== null &&
    callsEventRevision !== null &&
    callsEventRevision <= lastCallsRevision
  ) {
    callsDirty = false;
    return;
  }
  callsDirty = false;
  scheduleCallsAutoRefresh(root, ctx, 80);
}

function scheduleCallsAutoRefresh(root, ctx, delay = 180) {
  if (liveDisposed || ctx?.state?.page !== 'external') return;
  if (callsAutoTimer) clearTimeout(callsAutoTimer);
  callsAutoTimer = setTimeout(() => {
    callsAutoTimer = null;
    if (liveDisposed || ctx?.state?.page !== 'external') return;
    if (!callsPanelVisible || document.hidden) {
      callsDirty = true;
      return;
    }
    loadCalls(root, ctx, { silent: true, auto: true });
  }, Math.max(0, delay));
}

function handleCallsRevision(root, ctx, rawRevision) {
  if (liveDisposed) return;
  const revision = Number(rawRevision);
  if (!Number.isFinite(revision)) return;
  callsEventRevision = revision;
  // A different revision means the log changed; a lower revision than the
  // last load can happen after a service restart (revision resets to 0).
  if (lastCallsRevision !== null && revision === lastCallsRevision) return;
  if (!callsPanelVisible || document.hidden || callsLoading) {
    callsDirty = true;
    return;
  }
  callsDirty = false;
  scheduleCallsAutoRefresh(root, ctx);
}

function updateCallsLiveIndicator(root) {
  const el = root?.querySelector?.('#external-calls-live');
  if (!el) return;
  let mode = 'idle';
  let label = '查看时自动刷新';
  let title = '仅当您正在查看外部调用记录时，监听新调用并自动刷新';
  if (callsPanelVisible && !document.hidden) {
    if (callsStreamOpen) {
      mode = 'live';
      label = '实时刷新中';
      title = '正在查看外部调用记录：有新调用会自动刷新';
    } else {
      mode = 'connecting';
      label = '连接实时刷新…';
      title = '正在连接实时刷新通道';
    }
  }
  el.dataset.mode = mode;
  el.title = title;
  const text = el.querySelector('span');
  if (text) text.textContent = label;
}

function closeCallsStream() {
  if (callsStreamRetry) {
    clearTimeout(callsStreamRetry);
    callsStreamRetry = null;
  }
  const es = callsStream;
  callsStream = null;
  callsStreamOpen = false;
  if (es) {
    es.onopen = null;
    es.onmessage = null;
    es.onerror = null;
    es.close();
  }
}

function connectCallsStream(root, ctx) {
  if (liveDisposed || callsStream || document.hidden || !callsPanelVisible) return;
  if (ctx?.state?.page !== 'external' || !root.isConnected) return;
  if (typeof EventSource === 'undefined') return;
  const es = new EventSource('/api/external/calls/stream');
  callsStream = es;
  callsStreamOpen = false;
  updateCallsLiveIndicator(root);
  es.onopen = () => {
    if (callsStream !== es) return;
    callsStreamOpen = true;
    updateCallsLiveIndicator(root);
  };
  es.onmessage = (event) => {
    if (callsStream !== es) return;
    let payload;
    try {
      payload = JSON.parse(event.data || '{}');
    } catch {
      return;
    }
    handleCallsRevision(root, ctx, payload?.revision);
  };
  es.onerror = () => {
    if (callsStream !== es) return;
    callsStreamOpen = false;
    updateCallsLiveIndicator(root);
    if (es.readyState === EventSource.CLOSED) {
      closeCallsStream();
      updateCallsLiveIndicator(root);
      if (!liveDisposed && callsPanelVisible && !document.hidden) {
        callsStreamRetry = setTimeout(() => {
          callsStreamRetry = null;
          connectCallsStream(root, ctx);
        }, 3000);
      }
    }
  };
}

function setCallsPanelVisibility(root, ctx, visible) {
  if (liveDisposed || callsPanelVisible === visible) return;
  callsPanelVisible = visible;
  if (visible) {
    if (!document.hidden) connectCallsStream(root, ctx);
    updateCallsLiveIndicator(root);
    const stale =
      callsDirty ||
      Boolean(lastCallsError) ||
      (callsEventRevision !== null &&
        (lastCallsRevision === null || callsEventRevision !== lastCallsRevision));
    if (stale) {
      if (callsLoading || document.hidden) {
        callsDirty = true;
      } else {
        callsDirty = false;
        scheduleCallsAutoRefresh(root, ctx, 0);
      }
    }
  } else {
    if (callsAutoTimer) {
      clearTimeout(callsAutoTimer);
      callsAutoTimer = null;
      callsDirty = true;
    }
    closeCallsStream();
    updateCallsLiveIndicator(root);
  }
}

function initCallsLiveUpdates(root, ctx) {
  liveDisposed = false;
  callsPanelVisible = false;
  callsDirty = false;
  callsEventRevision = null;
  callsStreamOpen = false;
  const card = root.querySelector('.external-calls-card');
  if (card && typeof IntersectionObserver !== 'undefined') {
    liveObserver = new IntersectionObserver(
      (entries) => {
        if (liveDisposed) return;
        const entry = entries[entries.length - 1];
        setCallsPanelVisibility(root, ctx, Boolean(entry?.isIntersecting));
      },
      { rootMargin: '-8% 0px -8% 0px', threshold: 0 },
    );
    liveObserver.observe(card);
  } else if (card) {
    setCallsPanelVisibility(root, ctx, true);
  }
  liveVisibilityHandler = () => {
    if (liveDisposed) return;
    if (document.hidden) {
      closeCallsStream();
      updateCallsLiveIndicator(root);
    } else if (callsPanelVisible) {
      connectCallsStream(root, ctx);
      updateCallsLiveIndicator(root);
    }
  };
  document.addEventListener('visibilitychange', liveVisibilityHandler);
  updateCallsLiveIndicator(root);
  return () => {
    liveDisposed = true;
    if (liveObserver) {
      liveObserver.disconnect();
      liveObserver = null;
    }
    if (liveVisibilityHandler) {
      document.removeEventListener('visibilitychange', liveVisibilityHandler);
      liveVisibilityHandler = null;
    }
    if (callsAutoTimer) {
      clearTimeout(callsAutoTimer);
      callsAutoTimer = null;
    }
    closeCallsStream();
    callsPanelVisible = false;
    callsDirty = false;
    callsEventRevision = null;
    callsStreamOpen = false;
  };
}