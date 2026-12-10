export class ApiError extends Error {
  constructor(public status: number, message: string, public data?: any) { super(message); this.name='ApiError'; }
}
export function getToken(): string | null {
  return localStorage.getItem('hostable_token');
}
export function websocketUrl(path: string): string {
  const url = new URL('/api/ws/' + path, window.location.href);
  url.protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  url.searchParams.set('token', getToken() || '');
  return url.toString();
}
type RequestOptions = {
  headers?: Record<string, string>;
  signal?: AbortSignal;
};

async function request(path: string, method = 'GET', body?: unknown, options: RequestOptions = {}) {
  const res = await fetch('/api' + path, {
    method,
    signal: options.signal,
    headers: {
      Authorization: 'Bearer ' + getToken(),
      ...options.headers,
      ...(body !== undefined ? { 'Content-Type': 'application/json' } : {}),
    },
    ...(body !== undefined ? { body: JSON.stringify(body) } : {}),
  });
  if (res.status === 401) {
    window.dispatchEvent(new CustomEvent('hostable-logout'));
    throw new Error('Unauthorized');
  }
  if (res.status === 204) return undefined;
  const text = await res.text();
  let data: any;
  try { data = JSON.parse(text); } catch { data = null; }
  if (!res.ok || data?.status === 'error') {
    throw new ApiError(res.status, data?.error || data?.message || text || 'Request failed (' + res.status + ')', data);
  }
  if (data === null) throw new Error('The server returned an invalid response');
  return data;
}
export const apiGet = (path: string, signal?: AbortSignal) => request(path, 'GET', undefined, { signal });
export const apiPost = (path: string, body: unknown, headers: Record<string, string> = {}) =>
  request(path, 'POST', body, { headers });
export const apiPut = (path: string, body: unknown) => request(path, 'PUT', body);
export const apiDelete = (path: string) => request(path, 'DELETE');
