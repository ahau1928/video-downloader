const HOST='com.jasonpan.video_downloader';
const $=id=>document.getElementById(id);
let current;
// The previous registration covered only verification pages opened by hand.
const verificationId='vd-youtube-verify-v2';
const legacyId='vd-youtube-verify';
const youtubeOrigins=['https://*.youtube.com/*'];
const enrolled = async () => (await chrome.scripting.getRegisteredContentScripts({ids:[verificationId]}))
  .some(script => script.id === verificationId);
async function canConfirm(tab) {
  if (tab.incognito || !tab.active || !document.hasFocus() || document.visibilityState !== 'visible' ||
      !/^https:\/\/www\.youtube\.com\/watch\?v=[A-Za-z0-9_-]{11}#vd-verify(?:-auto)?=[0-9a-f]{32}$/.test(tab.url)) return false;
  const [active] = await chrome.tabs.query({active:true,currentWindow:true});
  return active?.id === tab.id && active.url === tab.url && await enrolled() &&
    await chrome.permissions.contains({origins:youtubeOrigins});
}

async function toggleSync() {
  const on = $('auto').checked;
  $('auto').disabled = true;
  try {
    if (on) {
      if (current?.site !== 'youtube' || current.tab.incognito) throw Error('请在普通窗口的 YouTube 视频页开启。');
      if (!await chrome.permissions.request({origins:youtubeOrigins})) throw Error('未获得 YouTube 网站授权，自动同步保持关闭。');
      const result = await native({action:'ping'});
      if (!result.verification) throw Error('请先安装下载器 0.6.4 或更新版，再启用浏览器连接。');
      const registrations=await chrome.scripting.getRegisteredContentScripts({ids:[legacyId,verificationId]});
      if (registrations.some(s=>s.id===legacyId)) await chrome.scripting.unregisterContentScripts({ids:[legacyId]});
      await chrome.storage.session.remove('vdReady');
      if (!registrations.some(s=>s.id===verificationId)) await chrome.scripting.registerContentScripts([{
        id:verificationId, matches:['https://www.youtube.com/watch*'],
        js:['verify.js'], runAt:'document_idle', persistAcrossSessions:true
      }]);
      $('syncHint').textContent='';
      show('已开启。下次请在下载器打开的视频页完成验证，保持页面在前台并让视频正常播放。');
    } else {
      if (await enrolled()) await chrome.scripting.unregisterContentScripts({ids:[verificationId]});
      await chrome.storage.session.remove('vdReady');
      show('自动同步已关闭，仍可手动更新授权。');
    }
  } catch(e) { show(errorText(e),true); }
  finally { $('auto').checked = await enrolled().catch(()=>false); $('auto').disabled=false; }
}

// A normal visit, a hand-edited link or opening the popup alone cannot grant access.
// Require both a recent playback notification and a live, one-use desktop request.
async function prepareSync() {
  if (!chrome.scripting || !chrome.storage?.session) return;
  const on = await enrolled();
  if (!on && (current?.site !== 'youtube' || current.tab.incognito)) return;
  $('sync').hidden=false;
  $('auto').checked=on;
  $('auto').disabled=false;
  if (!on) $('syncHint').textContent='旧版用户请重新勾选一次。';
  if (!on || current?.site !== 'youtube') return;
  const {vdReady} = await chrome.storage.session.get('vdReady');
  if (!vdReady || vdReady.tabId !== current.tab.id || vdReady.url !== current.tab.url) return;
  await chrome.storage.session.remove('vdReady');
  const age = Date.now()-vdReady.at;
  if (!Number.isFinite(age) || age < 0 || age > 12000) return;
  // Chrome can construct the popup just before it receives focus.
  await new Promise(done=>setTimeout(done,200));
  if (!await canConfirm(current.tab)) return;
  await native({action:'sync_check',url:current.tab.url});
  await send('verified');
}
function show(message,error=false){$('status').textContent=message;$('status').classList.toggle('error',error)}
function supported(url){try{const u=new URL(url);if(u.protocol!=='https:'||u.username||u.password||u.port)return null;const h=u.hostname;if(h==='youtu.be'||h==='youtube.com'||h.endsWith('.youtube.com'))return 'youtube';if(h==='vimeo.com'||h.endsWith('.vimeo.com'))return 'vimeo';}catch{}return null}
async function initialize(){const [tab]=await chrome.tabs.query({active:true,currentWindow:true});const site=supported(tab?.url);if(!site){$('site').textContent='请打开视频页面';$('title').textContent='支持 YouTube 和 Vimeo';return}current={tab,site};$('site').textContent=site==='youtube'?'YouTube':'Vimeo';$('title').textContent=tab.title||tab.url;$('send').disabled=false;$('authorize').disabled=false;}
async function native(message){const response=await chrome.runtime.sendNativeMessage(HOST,message);if(!response?.ok)throw Error(response?.message||'下载器未返回有效响应');return response;}
function errorText(e){const text=String(e?.message||e);if(/host|native|specified|receiving end/i.test(text))return '无法连接下载器。请先安装 0.6.4 或更新版，在“网络与账号”点击“启用浏览器连接”，再检测一次。';return text}
async function send(action){if(!current)return;const {site,tab}=current;const origins=[`https://*.${site}.com/*`];
 try{
  // Request only the current site's permission, directly from this user gesture.
  if (action==='verified') {
    if (!await canConfirm(tab)) return;
    show('视频已正常播放，正在更新本机授权…');
  } else if(!await chrome.permissions.request({origins})){show('未授权，未读取或发送登录信息。');return}
  $('send').disabled=true;$('authorize').disabled=true;show('正在连接本机下载器…');
  const stores=await chrome.cookies.getAllCookieStores();const store=stores.find(s=>s.tabIds.includes(tab.id));if(!store)throw Error('无法确定当前浏览器个人资料，请使用普通窗口重试');
  const cookies=await chrome.cookies.getAll({domain:`${site}.com`,storeId:store.id});
  if(!cookies.length)throw Error('没有找到当前网站的 Cookie，请先登录后再试');
  if (action==='verified' && !await canConfirm(tab)) return;
  // Keep the single-use desktop marker out of queue links and history.
  const url=action==='send' ? tab.url.replace(/#vd-verify(?:-auto)?=[0-9a-f]{32}$/, '') : tab.url;
  const result=await native({action,url,cookies:cookies.map(({domain,path,name,value,secure,httpOnly,hostOnly,expirationDate})=>({domain,path,name,value,secure,httpOnly,hostOnly,expirationDate}))});show(result.message);
 }catch(e){show(errorText(e),true)}finally{$('send').disabled=false;$('authorize').disabled=false}
}
$('send').addEventListener('click',()=>send('send'));
$('authorize').addEventListener('click',()=>send('authorize'));
$('ping').addEventListener('click',async()=>{try{show((await native({action:'ping'})).message)}catch(e){show(errorText(e),true)}});
$('auto').addEventListener('change',toggleSync);
initialize().then(prepareSync).catch(e=>show(errorText(e),true));
