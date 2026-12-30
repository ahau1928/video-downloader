import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';

const read = file => fs.readFileSync(new URL('../extension/' + file, import.meta.url), 'utf8');
const script = read('verify.js');
const worker = read('worker.js');
const link = 'https://www.youtube.com/watch?v=abc_123-def#vd-verify=' + '0123456789abcdef'.repeat(2);
const automatic = link.replace('#vd-verify=', '#vd-verify-auto=');
const origin = 'https://*.youtube.com/*';
const id = 'vd-youtube-verify-v2';
const legacy = 'vd-youtube-verify';
const copy = data => JSON.parse(JSON.stringify(data));
function page(href = link, child = false) {
  const messages = [];
  let now = 0, poll, ads = false;
  const location = {href};
  const video = {
    currentTime: 0, playbackRate: 1, readyState: 3,
    getBoundingClientRect: () => ({width: 320, height: 240, left: 0, top: 0, right: 320, bottom: 240}),
    checkVisibility: () => true,
  };
  const window = Object.assign(new EventTarget(), {innerWidth: 800, innerHeight: 600});
  window.top = child ? {} : window;
  const document = Object.assign(new EventTarget(), {
    visibilityState: 'visible',
    getElementById: name => name === 'movie_player' && {
      matches: () => ads,
      querySelector: sel => sel === 'video.html5-main-video' ? video : null,
    },
  });
  vm.runInNewContext(script, {
    location, window, document, AbortController,
    Date: {now: () => now}, performance: {now: () => now},
    setInterval(fn, ms) { assert.equal(ms, 500); poll = fn; return 1; },
    clearInterval() { poll = undefined; },
    chrome: {runtime: {async sendMessage(msg) { messages.push(copy(msg)); }}},
  });
  return {messages, video, location, document, active: () => !!poll, ad: flag => { ads = flag; },
    step(count, advance = 0.5, ms = 500) {
      for (let i = 0; i < count; i++) { now += ms; video.currentTime += advance; poll?.(); }
    }};
}

for (const invalid of [link.replace('www.youtube.com', 'example.org'), link.replace('https:', 'http:'),
  automatic.replace('-auto=', '-autox='), automatic.slice(0, -1), automatic + '&other=1',
  link.split('#')[0], link + 'a', link.replace('abc_', ''), link.replace('#', '&pp=q#')]) {
  assert.equal(page(invalid).active(), false);
}
for (const url of [link, automatic]) {
  assert.equal(page(url, true).active(), false);
  const p = page(url);
  p.step(10, 0);
  p.ad(true); p.step(8);
  p.ad(false); p.video.paused = true; p.step(8);
  p.video.paused = false; p.document.visibilityState = 'hidden'; p.step(8);
  p.document.visibilityState = 'visible'; p.video.seeking = true; p.step(8);
  p.video.seeking = false; p.step(8, 33);
  p.video.checkVisibility = () => false; p.step(8);
  assert.equal(p.messages.length, 0);
  p.video.checkVisibility = () => true; p.step(3);
  assert.equal(p.messages.length, 0);
  p.step(12);
  assert.deepEqual(p.messages, [{type: 'vd-playing'}]);
  assert.equal(p.active(), false);
}
{
  const p = page();
  p.step(1);
  p.location.href = link.replace('abc_', 'def_');
  p.step(1);
  p.location.href = link;
  p.step(10);
  assert.equal(p.messages.length, 0);
  assert.equal(p.active(), false);
  const expired = page();
  expired.step(1, 0.5, 600000); expired.step(10);
  assert.equal(expired.active(), false);
  assert.equal(expired.messages.length, 0);
}

function harness({url = link, registered = true, permission = true, approved = true, popup = true,
  navigate = false, native = undefined} = {}) {
  const tab = {active: true, id: 3, windowId: 5, incognito: false, url};
  const sender = {frameId: 0, id: 'ext', tab, url, origin: 'https://www.youtube.com'};
  let receive, revoke, stored, installed;
  const calls = [];
  const chrome = {
    runtime: {
      id: 'ext',
      onInstalled: {addListener: fn => { installed = fn; }},
      onMessage: {addListener: fn => { receive = fn; }},
      async sendNativeMessage(host, message) {
        calls.push(['native', host, copy(message)]);
        if (native) return native();
        return {ok: approved};
      },
    },
    permissions: {
      async contains(args) { assert.deepEqual(copy(args), {origins: [origin]}); return permission; },
      onRemoved: {addListener: fn => { revoke = fn; }},
    },
    scripting: {
      async getRegisteredContentScripts(args) {
        assert.deepEqual(copy(args), {ids: [id]});
        return registered === 'legacy' ? [{id: legacy}] : registered ? [{id}] : [];
      },
      async unregisterContentScripts(args) { calls.push(['unregister', copy(args)]); },
    },
    tabs: {async get() {return navigate ? {...tab, url: 'https://example.org/'} : tab; }},
    storage: {session: {
      async set(data) {stored = copy(data); calls.push(['set', stored]);},
      async remove(key) {assert.equal(key, 'vdReady'); stored = undefined;},
    }},
    action: {async openPopup(options) {calls.push(['open', copy(options)]); if (!popup) throw Error('no popup');}},
  };
  vm.runInNewContext(worker, {chrome, Date: {now: () => 42}});
  return {calls, revoke, installed, stored: () => stored,
    simulate(changes = {}, tabChanges = {}, message = {type: 'vd-playing'}) {
      return new Promise(resolve => {
        const async = receive(message, {...sender, ...changes, tab: {...tab, ...tabChanges}}, r => resolve(r.ok));
        if (!async) resolve(false);
      });
    }};
}
for (const url of [link, automatic]) {
  const previous = harness({url, registered: 'legacy'});
  assert.equal(await previous.simulate(), false);
  assert.deepEqual(previous.calls, []);
  await previous.installed({reason: 'update'});
  assert.deepEqual(previous.calls, [['unregister', {ids: [legacy]}]]);
  const h = harness({url});
  for (const change of [{frameId: 1}, {id: 'foreign'}, {url: url + 'x'}, {origin: 'https://example.org'}]) {
    assert.equal(await h.simulate(change), false);
  }
  for (const change of [{incognito: true}, {active: false}, {url: 'https://example.org/'}, {id: -1}]) {
    assert.equal(await h.simulate({}, change), false);
  }
  assert.equal(await h.simulate({}, {}, {type: 'unknown'}), false);
  assert.equal(await h.simulate({url: url + 'x'}, {url: url + 'x'}), false);
  assert.equal(h.calls.length, 0);
  const pending = h.simulate();
  assert.equal(await h.simulate(), false);
  assert.equal(await pending, true);
  assert.deepEqual(h.calls, [
    ['native', 'com.jasonpan.video_downloader', {action: 'sync_check', url}],
    ['set', {vdReady: {tabId: 3, url, at: 42}}],
    ['open', {windowId: 5}],
  ]);
  await h.revoke({origins: [origin]});
  assert.equal(h.stored(), undefined);
  assert.deepEqual(h.calls.at(-1), ['unregister', {ids: [id]}]);
}
for (const config of [{registered: false}, {permission: false}, {approved: false}, {navigate: true},
  {native: () => {throw Error('unavailable');}}, {popup: false}]) {
  const h = harness(config);
  assert.equal(await h.simulate(), false);
  assert.equal(h.stored(), undefined);
  if (config.registered === false || config.permission === false) assert.equal(h.calls.length, 0);
  if (config.popup !== false) assert.equal(h.calls.some(([name]) => name === 'open'), false);
}
{
  let approve;
  const h = harness({native: () => new Promise(resolve => {approve = resolve;})});
  const pending = h.simulate();
  await new Promise(setImmediate);
  await h.revoke({origins: [origin]});
  approve({ok: true});
  assert.equal(await pending, false);
  assert.equal(h.stored(), undefined);
}
console.log('Playback and worker mocks passed: exact URL, playback progression, ads, expiry, scope, pending request, revocation, cleanup.');
