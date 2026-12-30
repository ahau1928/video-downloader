// Offline Vue test. Load the actual composables with Vite and replace desktop IPC.
import assert from 'node:assert/strict';
import { createServer } from 'vite';
import { computed, createRenderer, nextTick } from 'vue';
import { setImmediate } from 'node:timers/promises';

const calls = [];
let openId = 0;
globalThis.window = { __TAURI_INTERNALS__: {
  async invoke(name, args) {
    calls.push({ name, args });
    if (name === 'open_youtube') return 'ticket-' + ++openId;
    if (name === 'probe_video') {
      const {request} = args;
      if (!request.retry) throw Error('YouTube 要求验证登录或确认真人。');
      status(null);
      return {submitted_url:request.url, formats:[]};
    }
    if (name === 'youtube_status') return store.youtube.value;
    if (name === 'preview_details') throw Error('Artwork unavailable');
  },
} };
const server = await createServer({
  configFile:false, server:{middlewareMode:true, hmr:false, watch:null}, optimizeDeps:{noDiscovery:true},
});
const renderer = createRenderer({createComment:()=>({}), insert(){}, remove(){}, nextSibling(){}});
const link = 'https://youtu.be/abcdefghijk';
const other = 'https://youtu.be/ABCDEFGHIJK';
const events = name => calls.filter(c => c.name === name).map(c => c.args);
const settle = async () => { await nextTick(); await setImmediate(); };
let store;
function status(reason) {
  store.youtube.value = {revision:store.youtube.value.revision + 1, reason, retrying:false};
  return store.youtube.value.revision;
}

try {
  store = await server.ssrLoadModule('/src/store.ts');
  const {usePreview} = await server.ssrLoadModule('/src/usePreview.ts');
  const {useVerification} = await server.ssrLoadModule('/src/useVerification.ts');
  const {snapshot, settings, verificationNeeded, verificationReady} = store;
  store.ready.value = true;
  async function scenario(run) {
    status(null);
    calls.length = 0;
    snapshot.tasks = [];
    snapshot.paused = false;
    settings.auto_open_youtube = true;
    settings.download_after_verification = true;
    verificationReady.value = '';
    verificationNeeded.value = undefined;
    const downloads = [];
    let panel;
    const app = renderer.createApp({setup(){
      const p = usePreview(()=>{});
      const queue = computed(()=>snapshot.tasks.filter(store.heldByYouTube));
      const v = useVerification(p.url,p.previewId,p.held,queue,p.analyze,async()=>{
        downloads.push(p.metadata.value.submitted_url);
        p.url.value = '';
      });
      panel = {...p,...v,downloads};
      return ()=>null;
    }});
    app.mount({});
    try { await run(panel); assert.equal(store.error.value,''); }
    finally { app.unmount(); }
  }
  async function challenge(panel) {
    panel.pasteUrl(link);
    await settle();
    const preview_id = events('probe_video')[0].request.preview_id;
    const revision = status('verify');
    verificationNeeded.value = {revision,preview_id,url:link,task_id:null};
    await settle();
    return revision;
  }
  await scenario(async panel=>{
    const revision = await challenge(panel);
    assert.deepEqual(events('open_youtube'),[{url:link,revision}]);
    const ticket = panel.pendingSync.value.id;
    store.grantRevision.youtube++;
    verificationReady.value = 'unrelated';
    await settle();
    assert.equal(events('probe_video').length,1);
    verificationReady.value = ticket;
    await settle();
    verificationReady.value = 'unrelated';
    await settle();
    verificationReady.value = ticket;
    await settle();
    assert.equal(events('probe_video').length,2);
    assert.equal(events('probe_video')[1].request.retry_revision,revision);
    assert.deepEqual(panel.downloads,[link]);
  });
  await scenario(async panel=>{
    await challenge(panel);
    const ticket = panel.pendingSync.value.id;
    panel.url.value = other;
    await settle();
    verificationReady.value = ticket;
    await settle();
    assert.deepEqual(events('cancel_youtube_sync'),[{id:ticket}]);
    assert.equal(events('probe_video').length,1);
    assert.equal(panel.downloads.length,0);
  });
  await scenario(async panel=>{
    settings.auto_open_youtube = false;
    settings.download_after_verification = false;
    await challenge(panel);
    assert.equal(events('open_youtube').length,0);
    panel.openYouTube();
    await settle();
    verificationReady.value = panel.pendingSync.value.id;
    await settle();
    assert.equal(panel.metadata.value.submitted_url,link);
    assert.equal(panel.downloads.length,0);
  });
  await scenario(async panel=>{
    const revision = status('verify');
    const task = (id,source,state='queued')=>({id,source,status:state,kind:'download',stage:'等待继续'});
    snapshot.settings.concurrency = 1;
    snapshot.tasks = [task('first',other), task('second',link), task('busy','https://vimeo.com/1','running')];
    verificationNeeded.value = {revision,task_id:'second',preview_id:null,url:link};
    await settle();
    assert.deepEqual(events('open_youtube'),[{url:link,revision}]);
    verificationReady.value = panel.pendingSync.value.id;
    await settle();
    assert.equal(panel.waitingForSlot.value,true);
    assert.equal(events('retry_youtube_queue').length,0);
    snapshot.tasks.pop();
    await settle();
    assert.deepEqual(events('retry_youtube_queue'),[{taskId:'second',revision}]);
    assert.equal(panel.downloads.length,0);
  });
  console.log('Desktop verification passed: matched resume, replacement, opt-outs, exact queued task and free slot.');
} finally {
  await server.close();
}
