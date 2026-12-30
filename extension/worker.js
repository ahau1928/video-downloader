const HOST = 'com.jasonpan.video_downloader';
const REGISTRATION = 'vd-youtube-verify-v2';
const ORIGIN = 'https://*.youtube.com/*';
const WATCH = /^https:\/\/www\.youtube\.com\/watch\?v=[A-Za-z0-9_-]{11}#vd-verify(?:-auto)?=[0-9a-f]{32}$/;
let opening = false;
let permissionRevision = 0;

// Retire the old manual-only enrollment. Only the popup can enroll version 2.
chrome.runtime.onInstalled.addListener(async ({reason}) => {
  if (reason !== 'update') return;
  await chrome.scripting.unregisterContentScripts({ids: ['vd-youtube-verify']}).catch(() => {});
});

function matchesTab(tab, url) {
  return tab?.active === true && tab.incognito === false && tab.url === url &&
    Number.isInteger(tab.id) && tab.id >= 0 && Number.isInteger(tab.windowId) && tab.windowId >= 0;
}
async function enabled() {
  if (!await chrome.permissions.contains({origins: [ORIGIN]})) return false;
  const scripts = await chrome.scripting.getRegisteredContentScripts({ids: [REGISTRATION]});
  return scripts.some(s => s.id === REGISTRATION);
}
async function ready(tab) {
  const revision = permissionRevision;
  if (!await enabled()) return false;
  const result = await chrome.runtime.sendNativeMessage(HOST, {action: 'sync_check', url: tab.url});
  if (result?.ok !== true || revision !== permissionRevision || !await enabled()) return false;
  // The user might have changed tabs or navigated while the native host started.
  const current = await chrome.tabs.get(tab.id);
  if (!matchesTab(current, tab.url) || current.windowId !== tab.windowId || revision !== permissionRevision) return false;
  await chrome.storage.session.set({vdReady: {tabId: tab.id, url: tab.url, at: Date.now()}});
  if (revision !== permissionRevision) return false;
  await chrome.action.openPopup({windowId: tab.windowId});
  return true;
}

chrome.runtime.onMessage.addListener((message, sender, reply) => {
  if (opening || message?.type !== 'vd-playing' || sender.id !== chrome.runtime.id ||
      sender.frameId !== 0 || !matchesTab(sender.tab, sender.url) || !WATCH.test(sender.url) ||
      (sender.origin && sender.origin !== 'https://www.youtube.com')) return false;
  opening = true;
  ready(sender.tab).catch(() => false).then(async ok => {
    if (!ok) await chrome.storage.session.remove('vdReady').catch(() => {});
    opening = false;
    reply({ok});
  });
  return true;
});

chrome.permissions.onRemoved.addListener(async removed => {
  if (!removed.origins?.length) return;
  if (!removed.origins.includes(ORIGIN) && await chrome.permissions.contains({origins: [ORIGIN]})) return;
  permissionRevision++;
  await chrome.storage.session.remove('vdReady').catch(() => {});
  await chrome.scripting.unregisterContentScripts({ids: [REGISTRATION]}).catch(() => {});
});
