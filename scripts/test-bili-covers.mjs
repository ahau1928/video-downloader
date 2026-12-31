// Offline coverage for visible covers, including pre-0.6.6 queue entries.
import assert from 'node:assert/strict';
import { setImmediate as tick } from 'node:timers/promises';
import { createServer } from 'vite';

const pending = [];
const seen = [];
globalThis.window = {__TAURI_INTERNALS__:{invoke(name,args) {
  assert.equal(name, 'bili_thumbnail');
  assert.equal(args.network.proxy_mode, 'system');
  seen.push(args.url);
  return new Promise(resolve => pending.push(resolve));
}}};
const server = await createServer({
  configFile:false, server:{middlewareMode:true,hmr:false,watch:null}, optimizeDeps:{noDiscovery:true},
});
try {
  const {biliImageUrl,requestCover} = await server.ssrLoadModule('/src/biliCovers.ts');
  const {snapshot} = await server.ssrLoadModule('/src/store.ts');
  const legacy = 'http://i0.hdslb.com/bfs/archive/first.jpg';
  const first = 'https://i0.hdslb.com/bfs/archive/first.jpg';
  assert.equal(biliImageUrl(legacy),first);
  assert.equal(biliImageUrl(legacy.slice(5)),first);
  assert.equal(biliImageUrl('https://i0.hdslb.com.invalid/bfs/first.jpg'),'');
  assert.equal(biliImageUrl('data:image/png;base64,xxx'),'');
  const image = 'data:image/webp;base64,ZXhhbXBsZQ==';
  const received = [];
  const display = data => received.push(data);
  const cancelFirst = requestCover(first, () => assert.fail('removed tile received a response'));
  requestCover(first, display);
  cancelFirst();
  assert.deepEqual(seen,[first]);
  for (const file of ['two','three','four']) requestCover(first.replace('first',file), display);
  const offscreen = requestCover(first.replace('first','hidden'),display);
  offscreen();
  assert.equal(pending.length,3,'limit background images');
  pending.shift()(image);
  await tick();
  assert.equal(pending.length,3);
  assert.deepEqual(received,[image]);
  requestCover(first,display);
  assert.deepEqual(received,[image,image],'use cache when moving between selection and queue');
  pending.splice(0).forEach(resolve => resolve(null));
  await tick();
  assert.equal(seen.length,4,'never load a queued tile removed before it became active');
  assert.ok(!seen.some(url=>url.includes('hidden')));
  snapshot.bili_guard.blocked = true;
  requestCover(first,display);
  requestCover(first.replace('first','blocked'),display);
  assert.equal(received.length,3,'existing cached covers stay visible');
  snapshot.bili_guard.blocked = false;
  snapshot.bili_guard.rest_until = Date.now()/1000 + 600;
  requestCover(first.replace('first','rest'),display);
  assert.equal(seen.length,4,'no HTTP requests during breaks or 412 holds');
  console.log('Cover loading passed: legacy HTTPS upgrade, shared requests, bounded concurrency, cache and cancellation.');
} finally {
  await server.close();
}
