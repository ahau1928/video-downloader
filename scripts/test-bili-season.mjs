// Run with node scripts/test-bili-season.mjs. Vite loads the real composable
// without an HTTP listener. Only the desktop commands are replaced.
import assert from 'node:assert/strict';
import { setImmediate } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';
import { createRenderer, nextTick } from 'vue';

const url = 'https://space.bilibili.com/10000001/lists/20000002?type=season';
// Entry 4 repeats the previous page's last video with a different title.
const rows = [...'1233456'].map((suffix, index) => ({
  bvid: 'BV1Demo0000' + suffix, position: index + 1,
  title: '合集 · 第 ' + (index + 1) + ' 话', duration: 27 + index,
  cover: index === 1 ? null : 'https://i0.hdslb.com/bfs/archive/' + index + '.jpg',
}));
const page = n => ({
  name: '分页测试合集', folder:'分页测试合集', page: n, page_size: 3, total: rows.length,
  items: rows.slice((n - 1) * 3, n * 3),
});
const unique = [...rows.slice(0, 3), ...rows.slice(4)];
const settle = async () => { await nextTick(); await setImmediate(); };
function deferred() {
  let resolve;
  const promise = new Promise(done => { resolve = done; });
  return {promise, resolve};
}

let ipc;
globalThis.window = {__TAURI_INTERNALS__: {invoke: (...args) => ipc(...args)}};
const server = await createServer({
  root: fileURLToPath(new URL('../', import.meta.url)), configFile: false,
  server: {middlewareMode: true, hmr: false, watch: null}, optimizeDeps: {noDiscovery: true},
});
const renderer = createRenderer({createComment: () => ({}), insert() {}, remove() {}, nextSibling() {}});
try {
  const store = await server.ssrLoadModule('/src/store.ts');
  const {useBiliSeason, seasonNumber} = await server.ssrLoadModule('/src/useBiliSeason.ts');
  assert.equal(seasonNumber(32,82), '032');
  assert.equal(seasonNumber(27,1200), '0027');
  const {settings, frozenSettings} = store;
  store.ready.value = true;

  async function scenario(run) {
    Object.assign(settings, {quality_height: 1080, output_mode: 'compatible', output_dir: '视频目录'});
    settings.subtitles.enabled = true;
    const plan = frozenSettings();
    const s = {trace: [], pages: [], adds: [], canceled: [], finished: 0, read: page,
      add: r => r.sources.length};
    const unexpected = [];
    ipc = async (cmd, args) => {
      if (cmd === 'bili_season_page') {
        s.trace.push('read' + args.page);
        s.pages.push(args);
        return s.read(args.page);
      }
      if (cmd === 'add_tasks') {
        const request = structuredClone(args.request);
        s.trace.push('add' + request.sources.length);
        s.adds.push(request);
        return s.add(request);
      }
      if (cmd === 'cancel_preview') return void s.canceled.push(args.id);
      unexpected.push(cmd);
      throw Error('Unexpected desktop command ' + cmd);
    };
    s.checkQueue = (expected, start) => {
      assert.deepEqual(s.adds.flatMap(r => r.sources),
        expected.map(row => 'https://www.bilibili.com/video/' + row.bvid));
      assert.deepEqual(s.adds.flatMap(r => r.titles), expected.map(row => row.title));
      assert.deepEqual(s.adds.flatMap(r => r.season.positions), expected.map(row => row.position));
      assert.deepEqual(s.adds.flatMap(r => r.season.covers), expected.map(row => row.cover));
      for (const r of s.adds) {
        assert.equal(r.season.name,'分页测试合集');
        assert.equal(r.season.total,rows.length);
        assert.equal(r.kind, 'download');
        assert.equal(r.start, start);
        assert.equal(r.metadata, null);
        assert.equal(r.video_format_id, null);
        assert.equal(r.audio_format_id, null);
        assert.deepEqual(r.settings, plan);
      }
    };
    let panel;
    const app = renderer.createApp({setup() {
      panel = useBiliSeason(url, frozenSettings, () => s.finished++);
      return () => null;
    }});
    app.mount({});
    let mounted = true;
    s.dispose = () => { if (mounted) app.unmount(); mounted = false; };
    try {
      assert.deepEqual(s.trace, ['read1'], 'start reading immediately');
      await settle();
      assert.deepEqual(s.trace, ['read1'], 'preview must not fetch later pages or add tasks');
      assert.deepEqual(panel.current.value, page(1));
      assert.equal(panel.pageCount.value, 3);
      await run(panel, s);
      assert.deepEqual(unexpected, [], 'no per-video probes, artwork requests or unrelated IPC');
      for (const request of s.pages) {
        assert.equal(request.url, url);
        assert.deepEqual(request.network, store.proxySettings.value);
        assert.ok(Number.isSafeInteger(request.id));
      }
    } finally { s.dispose(); }
  }

  await scenario(async (p, s) => {
    const firstCommit = deferred();
    s.add = r => s.adds.length === 1 ? firstCommit.promise : r.sources.length;
    const downloading = p.downloadAll();
    await settle();
    assert.deepEqual(s.trace, ['read1', 'add3'], 'page 2 must wait for the first queue commit');
    await p.downloadAll(); // A second click while adding must be ignored.
    firstCommit.resolve(3);
    await downloading;
    assert.deepEqual(s.trace, ['read1', 'add3', 'read2', 'add2', 'read3', 'add1']);
    s.checkQueue(unique, true);
    assert.equal(p.processed.value, 7);
    assert.equal(p.added.value, 6);
    assert.equal(s.finished, 1);
  });

  await scenario(async (p, s) => {
    s.read = () => { throw Error('page unavailable'); };
    await p.downloadAll();
    assert.match(p.error.value, /page unavailable/);
    assert.equal(s.finished, 0);
    assert.equal(p.nextPage.value, 2);
    assert.equal(p.processed.value, 3);
    s.checkQueue(rows.slice(0, 3), true);
    settings.quality_height = 480;
    settings.subtitles.enabled = false;
    s.read = page;
    await p.downloadAll();
    assert.deepEqual(s.trace, ['read1', 'add3', 'read2', 'read2', 'add2', 'read3', 'add1']);
    s.checkQueue(unique, true); // Keep the initial plan and previously submitted IDs.
    assert.equal(p.error.value, '');
    assert.equal(s.finished, 1);
  });

  for (const start of [true, false]) await scenario(async (p, s) => {
    for (const n of [3, 2, 1]) {
      await p.visit(n);
      const row = p.current.value.items.at(-1);
      p.picked.set(row.bvid, row);
    }
    await p.downloadSelected(start);
    assert.deepEqual(s.trace, ['read1', 'read3', 'read2', 'add3']);
    s.checkQueue([rows[2], rows[5], rows[6]], start);
    assert.equal(p.picked.size, 0);
    assert.equal(s.finished, 1);
  });

  await scenario(async (p, s) => {
    const late = deferred();
    s.read = n => n === 2 ? late.promise : page(n);
    const obsolete = p.visit(2);
    p.cancelRead();
    await p.visit(3);
    late.resolve(page(2));
    await obsolete;
    assert.deepEqual(s.canceled, [s.pages[1].id]);
    assert.deepEqual(p.current.value, page(3));
    assert.equal(p.loading.value, 0);
    assert.equal(s.adds.length, 0);
  });

  await scenario(async (p, s) => {
    const late = deferred();
    s.read = () => late.promise;
    const running = p.downloadAll();
    await settle();
    assert.deepEqual(s.trace, ['read1', 'add3', 'read2']);
    s.dispose(); // Replacing the link removes the panel during page 2.
    late.resolve(page(2));
    await running;
    assert.deepEqual(s.canceled, [s.pages[1].id]);
    s.checkQueue(rows.slice(0, 3), true);
    assert.equal(s.finished, 0);
  });
  console.log('Bilibili season tests passed: lazy pages, queue order, deduplication, settings, retry, selection and cancellation.');
} finally {
  await server.close();
}
