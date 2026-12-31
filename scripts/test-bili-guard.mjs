// Offline test of the Vue store and preview guards. No sites are contacted.
import assert from 'node:assert/strict';
import { setImmediate, setTimeout } from 'node:timers/promises';
import { createRenderer, nextTick } from 'vue';
import { createServer } from 'vite';

const seen = [];
const probe = url => ({title:'video',webpage_url:url,formats:[]});
let complete;
globalThis.window = {__TAURI_INTERNALS__:{async invoke(cmd, args) {
  seen.push(cmd);
  if (cmd === 'probe_video') {
    if (args.request.url.includes('pending')) return new Promise(resolve => {complete = resolve;});
    return probe(args.request.url);
  }
  if (cmd === 'preview_details') return probe('https://vimeo.com/10');
  if (cmd === 'cancel_preview') return;
  throw new Error('Unexpected command ' + cmd);
}}};
const server = await createServer({configFile:false,
  server:{middlewareMode:true,hmr:false,watch:null}, optimizeDeps:{noDiscovery:true},
});
try {
  const {isBiliLink} = await server.ssrLoadModule('/src/links.ts');
  const {snapshot, ready, settings, label, heldByBili, biliBlocked} = await server.ssrLoadModule('/src/store.ts');
  const {usePreview} = await server.ssrLoadModule('/src/usePreview.ts');
  assert.equal(settings.bili_batch_size,20);
  assert.equal(settings.bili_rest_minutes,10);
  assert.equal(settings.bili_concurrency,1);
  const sources = ['https://bilibili.com','https://WWW.bilibili.com./video/demo','https://b23.tv/demo','https://a.b23.tv/path'];
  for (const url of sources) assert.ok(isBiliLink(url));
  for (const url of ['https://bilibili.com.test/','https://nobilibili.com/','https://vimeo.com/?url=https://b23.tv','file://bilibili.com']) {
    assert.ok(!isBiliLink(url));
  }
  const guard = snapshot.bili_guard;
  const task = {source:sources[0],kind:'download',status:'queued'};
  const other = {...task,source:'https://vimeo.com/10'};
  const renderer = createRenderer({createComment: () => ({}), insert(){}, remove(){}, nextSibling(){}});
  ready.value = true;
  let preview;
  const app = renderer.createApp({setup(){
    preview = usePreview(() => {});
    return () => null;
  }});
  app.mount({});
  try {
    guard.rest_until = Math.ceil(Date.now()/1000) + 120;
    assert.equal(label(task),'B 站休息中');
    assert.ok(heldByBili(task) && !biliBlocked(task));
    assert.equal(label(other),'排队中');
    assert.ok(!heldByBili({...task,kind:'transcode'}));
    for (const source of sources) {
      preview.pasteUrl(source);
      await preview.analyze(true,true);
    }
    assert.deepEqual(seen,[]);
    guard.blocked = true;
    guard.rest_until = 0;
    assert.equal(label(task),'B 站已暂停');
    assert.equal(label({...task,status:'waiting'}),'等待开始');
    assert.equal(label({...task,status:'interrupted'}),'待恢复');
    assert.ok(biliBlocked(task));
    preview.pasteUrl(sources[0]);
    await preview.analyze(true,true);
    assert.deepEqual(seen,[]);
    preview.pasteUrl(other.source);
    await setImmediate();
    assert.deepEqual(seen,['probe_video','preview_details']);
    assert.equal(preview.biliOnHold.value,false);
    guard.blocked = false;
    preview.pasteUrl(sources[0] + '/pending');
    guard.blocked = true;
    await nextTick();
    complete(probe(sources[0]));
    await setImmediate();
    assert.equal(preview.probing.value,false);
    assert.equal(preview.metadata.value,null);
    guard.blocked = false;
    await setTimeout(360);
    assert.deepEqual(seen,['probe_video','preview_details','probe_video','cancel_preview'],
      'no follow-up details or implicit retry of a blocked preview');
  } finally { app.unmount(); }
  console.log('Bilibili protection passed: site scope, countdown, queue labels, no preview retries, other sites unaffected.');
} finally { await server.close(); }
