// Exercise the real update store and Vue views without a browser, network, or installer.
import assert from 'node:assert/strict';
import { setImmediate } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { createSSRApp } from 'vue';
import { renderToString } from 'vue/server-renderer';
import { createServer } from 'vite';
import vue from '@vitejs/plugin-vue';

const events = new Map();
const calls = [];
let respond;
globalThis.window = {
  __TAURI_INTERNALS__: {
    transformCallback: callback => callback,
    async invoke(cmd, args) {
      if (cmd === 'plugin:event|listen') {
        events.set(args.event, args.handler);
        return 1;
      }
      if (cmd === 'plugin:event|unlisten') return;
      if (cmd === 'open_app_link') { calls.push(args.key); return; }
      assert.equal(cmd, 'app_update', 'software updates must never use manage_tools');
      calls.push(args.action);
      return respond(args.action);
    },
  },
  __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener(name) { events.delete(name); } },
};
const server = await createServer({
  root: fileURLToPath(new URL('../', import.meta.url)), configFile:false, plugins:[vue()],
  server:{middlewareMode:true, hmr:false, watch:null}, optimizeDeps:{noDiscovery:true},
});
let dispose;
try {
  const store = await server.ssrLoadModule('/src/store.ts');
  const client = await server.ssrLoadModule('/src/appUpdate.ts');
  const { default:about } = await server.ssrLoadModule('/src/components/AboutApp.vue');
  const { default:tools } = await server.ssrLoadModule('/src/components/DownloadTools.vue');
  const { toolState } = await server.ssrLoadModule('/src/toolVersions.ts');
  const render = component => renderToString(createSSRApp(component), {});
  const { appUpdate, appBadge, startAppUpdates, updateApp, openAppLink, updateProgress } = client;
  const idle = appUpdate.value;
  const available = {
    ...idle, phase:'available', version:'10.1.0', kind:'light',
    date:'2027-03-02T00:00:00Z', notes:'- <img src="external">', total:100,
  };
  const emit = event => events.get('app-update')({payload:event});
  respond = () => idle;
  dispose = await startAppUpdates();
  await setImmediate();
  assert.deepEqual(calls, ['status'], 'only a cached status request at startup');
  assert.equal(store.settings.auto_app_update, true);
  store.settings.auto_app_update = false;
  await updateApp('auto');
  assert.deepEqual(calls, ['status']);
  assert.equal(store.settings.auto_update, true);
  store.settings.auto_update = false;
  store.settings.auto_app_update = true;
  respond = () => available;
  await updateApp('auto');
  assert.deepEqual(calls, ['status', 'auto']);
  assert.equal(appBadge.value, '发现新版本');
  const availableHTML = await render(about);
  assert.match(availableHTML, /立即升级/);
  assert.match(availableHTML, /精简升级包/);
  assert.match(availableHTML, /2027-03-02/);
  assert.match(availableHTML, /&lt;img/);
  assert.doesNotMatch(availableHTML, /检查工具更新|<img src="external"/);

  const toolHTML = await render(tools);
  assert.match(toolHTML, /检查工具更新/);
  assert.match(toolHTML, /恢复上一工具版本/);
  assert.doesNotMatch(toolHTML, /立即升级/);
  assert.deepEqual(calls, ['status', 'auto'], 'opening a panel must not download anything');
  // The bundled copy can stay old even after a successful independent update.
  const active = version => ({ version, source:'独立更新', bundled_version:'9.0.1', available:true });
  const ffmpeg = active('ffmpeg version 9.1-essentials_build-www.gyan.dev Copyright');
  const probe = active('ffprobe version 9.1-essentials_build-www.gyan.dev Copyright');
  const stale = {name:'ffmpeg',version:'9.1',available:true,updated:false,comparable:true};
  assert.equal(toolState(ffmpeg, stale, probe).version, '9.1');
  assert.equal(toolState(ffmpeg, stale, probe).phase, 'current', 'automatic update superseded a check');
  assert.equal(toolState(ffmpeg, {...stale,updated:true}, probe).phase, 'updated');
  assert.equal(toolState(ffmpeg, {...stale,version:'9.0.1'}, probe).phase, 'newer');
  assert.equal(toolState(ffmpeg, {...stale,version:'9.10'}, probe).phase, 'available');
  assert.equal(toolState(ffmpeg, {...stale,version:'9.10',updated:true}, probe).phase, 'inactive');
  assert.equal(toolState(ffmpeg, stale, active('ffprobe version 9.0.1')).phase, 'broken');
  assert.equal(toolState(active('deno 2.9.10 (stable)'), {...stale,version:'v2.9.10'}).phase, 'current');
  assert.equal(toolState(active('2026.12.12'), {...stale,version:'2026.08.19'}).phase, 'newer');
  assert.equal(toolState(active('ffmpeg version git-2026'), stale).phase, 'custom');
  for (const key of ['home','help','issues','releases','licenses']) await openAppLink(key);
  assert.deepEqual(calls.splice(2), ['home','help','issues','releases','licenses']);

  let done;
  respond = () => new Promise(resolve => { done = resolve; });
  const pending = updateApp('install');
  await updateApp('install');
  assert.equal(calls.filter(action => action === 'install').length, 1);
  emit({...available, phase:'busy', busy:2});
  done(available);
  await pending;
  assert.equal(appUpdate.value.phase, 'busy', 'late IPC reply cannot overwrite an event');

  respond = action => {
    if (action === 'wait') return {...available, phase:'waiting'};
    if (action === 'cancel') return available;
    if (action === 'install') return {...available, phase:'busy', busy:2};
    if (action === 'pause') return {...available, phase:'downloading', received:40};
    throw Error(action);
  };
  await updateApp('wait');
  assert.match(await render(about), /取消等待/);
  await updateApp('auto');
  assert.equal(calls.at(-1), 'wait', 'waiting for the queue blocks background checks');
  await updateApp('cancel');
  assert.equal(appUpdate.value.phase, 'available');
  await updateApp('install');
  await updateApp('pause');
  assert.equal(updateProgress.value, 40);
  assert.match(await render(about), /40%/);
  emit({...available, phase:'downloading', total:0});
  assert.equal(updateProgress.value, undefined);
  emit({...available, phase:'downloading', received:150});
  assert.equal(updateProgress.value, 100);
  emit({...available, phase:'installing'});
  assert.equal(appBadge.value, '安装中');
  emit({...available, phase:'error', error:'签名校验失败'});
  const errorHTML = await render(about);
  assert.match(errorHTML, /签名校验失败/);
  assert.doesNotMatch(errorHTML, /立即升级/);
  assert.equal(store.error.value, '', 'update errors must stay on About');
  respond = () => ({...idle, phase:'current', version:'0.0.1'});
  await updateApp('check');
  assert.match(await render(about), /无需升级/);
  assert.equal(appBadge.value, '');
  await updateApp('auto');
  assert.equal(calls.at(-1), 'check', 'a manual check suppresses the delayed startup check');
  console.log('Software update views passed: cache, independent settings, escaping, progress, queue actions, retry.');
} finally {
  dispose?.();
  await server.close();
}
