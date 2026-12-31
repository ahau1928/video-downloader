<script setup lang="ts">
import {ref,onBeforeUnmount,watch} from 'vue';
import {RefreshCw,Globe2,Unplug,SlidersHorizontal} from '@lucide/vue';
import {settings,biliHeld,snapshot,saveSettings,chooseDirectory,command,showError,desktop,notify,
  settingsTab as tab, activePage, refreshRoute, readingRoute, routeDescription, routeError, authRevision, frozenSettings} from '../store';
import BrowserAuthorization from './BrowserAuthorization.vue';
import BiliGuardSettings from './BiliGuardSettings.vue';
import DownloadTools from './DownloadTools.vue';
import AboutApp from './AboutApp.vue';
import { appBadge } from '../appUpdate';
const sections = [
  {id:'general',name:'常规'}, {id:'network',name:'网络与账号'}, {id:'encoding',name:'转码'},
  {id:'tools',name:'下载工具'}, {id:'about',name:'关于'},
];
const login=ref(false),qr=ref(''),loginText=ref('未登录');
let qrKey='',poll:ReturnType<typeof setTimeout>|undefined,loginGeneration=0;
let disposed=false;
const mode = ref(settings.proxy_mode);
const draft = ref(settings.proxy);
const networkError = ref('');
const saving = ref(false);
const routes = [
  {id:'system', name:'跟随系统', icon:Globe2},
  {id:'direct', name:'直连', icon:Unplug},
  {id:'manual', name:'手动代理', icon:SlidersHorizontal},
] as const;
async function applyMode(next: typeof settings.proxy_mode) {
  mode.value = next;
  networkError.value = '';
  if (next === 'manual') return;
  await applyRoute();
}
async function applyRoute() {
  if (saving.value) return;
  saving.value = true;
  networkError.value = '';
  try {
    const next = frozenSettings();
    next.proxy_mode = mode.value;
    if (mode.value === 'manual') next.proxy = draft.value.trim();
    await command('save_settings', { settings: next });
    settings.proxy = next.proxy;
    settings.proxy_mode = next.proxy_mode;
    if (mode.value === 'system') void refreshRoute();
    notify('网络设置已保存', 'settings');
  } catch (e) {
    networkError.value = String(e);
    if (mode.value !== 'manual') mode.value = settings.proxy_mode;
  } finally { saving.value = false; }
}
async function save(){try{await saveSettings()}catch(e){showError(e)}}
watch(biliHeld, held => {
  if (!held) return;
  loginGeneration++;
  clearTimeout(poll);
  qrKey = '';
  qr.value = '';
  loginText.value = login.value ? '已保存登录信息' : '未登录';
}, {flush:'sync'});
async function qrLogin() {
  if (biliHeld.value) return;
  const generation = ++loginGeneration;
  const current = () => generation === loginGeneration && !disposed && !biliHeld.value;
  clearTimeout(poll);
  qr.value = '';
  try {
    loginText.value = '正在生成二维码';
    const result = await command<{url:string;qrcode_key:string}>('start_bilibili_qr_login');
    if (!current()) return;
    qrKey = result.qrcode_key;
    const QRCode = await import('qrcode');
    const data = await QRCode.toDataURL(result.url, {width:196,margin:1});
    if (!current()) return;
    qr.value = data;
    loginText.value = '使用 Bilibili APP 扫码';
    const tick = async () => {
      if (!current()) return;
      try {
        const r = await command<{status:string;message:string;logged_in:boolean}>('poll_bilibili_qr_login',{qrcodeKey:qrKey});
        if (!current()) return;
        loginText.value = r.message;
        if (r.logged_in) {
          login.value = true;
          authRevision.value++;
          qr.value = '';
          notify('登录成功，可重新解析视频','settings');
        } else if (!['expired','error'].includes(r.status)) poll = setTimeout(tick,2000);
      } catch (e) { if (current()) loginText.value = String(e); }
    };
    poll = setTimeout(tick,1500);
  } catch (e) { if (current()) loginText.value = String(e); }
}
async function clearLogin(){loginGeneration++;clearTimeout(poll);try{await command('clear_bilibili_login');authRevision.value++;login.value=false;qr.value='';loginText.value='未登录'}catch(e){showError(e)}}
watch([activePage, tab], ([page, section]) => {
  if (page !== 'settings' || !desktop) return;
  if (section === 'network') {
    void refreshRoute();
    if (!qrKey) void command<{logged_in:boolean}>('get_bilibili_login_status')
      .then(r => { login.value = r.logged_in; loginText.value = r.logged_in ? '已保存登录信息' : '未登录'; })
      .catch(showError);
  }
}, {immediate:true});
onBeforeUnmount(()=>{disposed=true;loginGeneration++;clearTimeout(poll)});
</script>
<template>
  <div class="tabs settings-tabs">
    <button v-for="t in sections" :key="t.id" :class="{active:tab===t.id}"
      :aria-pressed="tab===t.id" @click="tab=t.id">
      {{t.name}}<span v-if="t.id==='about' && appBadge">{{appBadge}}</span>
    </button>
  </div>
  <DownloadTools v-show="tab==='tools'"/>
  <AboutApp v-if="tab==='about'"/>
<section v-else-if="tab==='general'"><div class="setting"><div><strong>默认保存目录</strong><p class="break">{{settings.output_dir||'尚未选择'}}</p></div><button class="button" @click="chooseDirectory().catch(showError)">选择目录</button></div><div class="setting"><strong>同时下载数量</strong><select v-model.number="settings.concurrency" @change="save" aria-label="同时下载数量"><option v-for="n in [1,2,3,4]" :value="n">{{n}} 项</option></select></div>
  <BiliGuardSettings/>
  <div class="setting"><strong>默认清晰度</strong><select v-model="settings.quality_height" @change="save" aria-label="默认清晰度"><option :value="null">最高可用</option><option v-for="n in [2160,1440,1080,720,480]" :key="n" :value="n">不超过 {{ n }}p</option></select></div><div class="setting"><strong>默认输出方式</strong><select v-model="settings.output_mode" @change="save" aria-label="默认输出方式"><option value="original">保留原始画质</option><option value="compatible">自动转码 · H.264 MP4</option><option value="audio">仅音频 · MP3</option><option value="subtitles">仅字幕 · SRT</option></select></div><div class="setting"><div><strong>队列与历史自动保存</strong><p>重启后，中断任务标记为“待恢复”，由你选择继续。</p></div><span class="success-text">已启用</span></div></section>
<section v-else-if="tab==='network'">
  <div class="route-config">
    <div class="inline spread">
      <strong>网络代理</strong>
      <button v-if="mode==='system'" class="button quiet" @click="refreshRoute" :disabled="readingRoute || !desktop">
        <RefreshCw :size="14" :class="{spin:readingRoute}"/>重新读取
      </button>
    </div>
    <div class="route-choices" role="group" aria-label="代理模式">
      <button class="button" v-for="route in routes" :key="route.id" :aria-pressed="mode===route.id"
        :disabled="saving" @click="applyMode(route.id)"><component :is="route.icon" :size="17"/>{{route.name}}</button>
    </div>
    <form v-if="mode==='manual'" class="inline" @submit.prevent="applyRoute">
      <input class="grow" v-model="draft" aria-label="代理地址" autocomplete="off" spellcheck="false"
        placeholder="http://127.0.0.1:7890" @input="networkError=''">
      <button class="button primary" :disabled="!draft.trim() || saving">保存代理</button>
    </form>
    <p v-if="mode==='manual'" class="fine">支持 HTTP、HTTPS 和 SOCKS5。保存后生效。</p>
    <p v-else-if="mode==='system'" class="fine">每次解析或下载时读取 Windows 代理和例外列表。未设置代理时直连，不修改系统配置。</p>
    <p v-else class="fine">直接连接网站，忽略系统代理。</p>
    <div v-if="networkError" class="error-text fine" role="alert">{{networkError}}</div>
    <div class="route-summary break" :class="{'error-text': routeError && settings.proxy_mode === 'system'}" role="status">
      当前线路　{{ routeDescription }}
    </div>
  </div>
  <BrowserAuthorization v-if="activePage === 'settings'"/><div class="setting"><div><strong>直接读取浏览器（备用）</strong><p>可能受数据库占用或加密限制；已保存的网站授权优先使用</p></div><select v-model="settings.cookies_browser" @change="save" aria-label="浏览器登录状态"><option value="">不使用</option><option value="edge">Microsoft Edge</option><option value="chrome">Chrome</option><option value="firefox">Firefox</option></select></div><div class="setting"><div><strong>Bilibili 账号</strong><p>{{loginText}}<template v-if="biliHeld"> · {{snapshot.bili_guard.blocked ? 'HTTP 412，请在下载页手动恢复后再扫码' : '休息结束后可扫码登录'}}</template></p></div><div class="inline"><button class="button" :disabled="biliHeld" @click="qrLogin">{{login?'重新扫码':'扫码登录'}}</button><button class="button quiet" :disabled="!login&&!qr" @click="clearLogin">清除登录</button></div></div><img v-if="qr" :src="qr" class="qr" alt="Bilibili 登录二维码"><p class="fine">可用清晰度取决于视频和账号权限。已加入队列的任务保留其设置。</p></section>
<section v-else-if="tab==='encoding'"><div class="output-plan">在转码页面选择编码、画质、音频及输出设置，点击“保存为默认设置”。本地转码设置不会改变下载页面的“自动转码 · H.264 MP4”。</div><div class="setting"><div><strong>保留源文件</strong><p>关闭后，仅在输出验证成功时删除源文件。</p></div><input type="checkbox" v-model="settings.keep_source" @change="save" aria-label="保留源文件"></div><div class="setting"><strong>同时转码数量</strong><span>1 项</span></div><p class="fine">输出使用独立文件名，同名文件自动避让。</p></section>
</template>
