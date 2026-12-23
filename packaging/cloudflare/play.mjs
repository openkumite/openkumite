// The uncompressed game and converter can exceed the 25 MiB static asset limit. Keep the URLs used
// by the loader and offline cache, and stream the release bytes without re-encoding.
const PACKED = ['/pkg/openkumite_bg.wasm', '/pkg/kumite_convert_web_bg.wasm'];
export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (!PACKED.includes(url.pathname) || !['GET', 'HEAD'].includes(request.method)) {
      return env.ASSETS.fetch(request);
    }
    url.pathname += '.gz';
    const asset = await env.ASSETS.fetch(url, { method: request.method });
    if (!asset.ok) return asset;
    const headers = new Headers(asset.headers);
    headers.set('Content-Type', 'application/wasm');
    headers.set('Content-Encoding', 'gzip');
    return new Response(asset.body, { headers, encodeBody: 'manual' });
  },
};
