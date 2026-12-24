export class ApiError extends Error {
  constructor(message, status = 0) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
  }
}

/**
 * Tiny fetch wrapper for the local PolyForge API.
 * Always throws ApiError with a human-readable Chinese message on failure.
 * External-facing routes require X-PolyForge-Caller; the embedded workbench
 * identifies itself as `polyforge-workbench` on every API request.
 */
export async function api(path, options = {}) {
  const headers = { ...(options.headers || {}) };
  if (
    typeof path === 'string' &&
    path.startsWith('/api/') &&
    !Object.keys(headers).some((key) => key.toLowerCase() === 'x-polyforge-caller')
  ) {
    headers['X-PolyForge-Caller'] = 'polyforge-workbench';
  }
  const init = { ...options, headers };
  if (init.body !== undefined && typeof init.body !== 'string' && !(init.body instanceof FormData)) {
    init.headers['Content-Type'] = 'application/json';
    init.body = JSON.stringify(init.body);
  }

  let response;
  try {
    response = await fetch(path, init);
  } catch {
    throw new ApiError('无法连接本地 PolyForge 服务，请确认程序仍在运行', 0);
  }

  const contentType = response.headers.get('content-type') || '';
  let payload = null;
  if (contentType.includes('application/json')) {
    payload = await response.json().catch(() => null);
  }

  if (!response.ok) {
    const message =
      payload?.error || payload?.message || `请求失败（HTTP ${response.status}）`;
    throw new ApiError(message, response.status);
  }
  return payload;
}

export function assetFilesUrl(provider, assetId, kind) {
  return `/api/providers/${encodeURIComponent(provider)}/assets/${encodeURIComponent(assetId)}/files?kind=${encodeURIComponent(kind)}`;
}

export function libraryAssetUrl(id) {
  return `/api/library/${encodeURIComponent(id)}`;
}