<script setup lang="ts">
import { computed, ref } from 'vue';
import {
  ArrowUpRight, BookOpen, CheckCircle2, ChevronRight, CircleAlert, Clock3,
  Download, FileText, MessageSquare, RefreshCw, ShieldCheck, SquareArrowOutUpRight,
} from '@lucide/vue';
import appConfig from '../../src-tauri/tauri.conf.json';
import { desktop, settings, saveSettings, showError } from '../store';
import {
  appUpdate as update, appCommandPending, canCheck, checkingApp, openAppLink, updateApp, updateProgress,
} from '../appUpdate';
import AppLogo from './AppLogo.vue';

const links = [
  { key: 'help', title: '使用说明', icon: BookOpen },
  { key: 'issues', title: '问题反馈', icon: MessageSquare },
  { key: 'licenses', title: '第三方开源许可', icon: FileText },
] as const;
const saving = ref(false);
async function setAutomatic(event: Event) {
  const previous = settings.auto_app_update;
  settings.auto_app_update = (event.target as HTMLInputElement).checked;
  saving.value = true;
  try { await saveSettings(); }
  catch (e) { settings.auto_app_update = previous; showError(e); }
  finally { saving.value = false; }
}
const version = computed(() => update.value.version.replace(/^v/i, ''));
const checked = computed(() => update.value.checked_at > 0
  ? new Date(update.value.checked_at * 1000).toLocaleString('zh-CN', { hour12: false, dateStyle:'short', timeStyle:'short' })
  : '');
const published = computed(() => update.value.date?.match(/^\d{4}-\d\d-\d\d/)?.[0]);
const available = computed(() => update.value.phase === 'available');
const downloading = computed(() => update.value.phase === 'downloading');
const waiting = computed(() => update.value.phase === 'waiting');
const installing = computed(() => update.value.phase === 'installing');
const showRelease = computed(() => available.value || downloading.value || waiting.value || installing.value || update.value.phase === 'busy');
const notes = computed(() => update.value.notes?.trim()
  .replace(/^#{1,6}\s+/gm, '').replace(/^[-*]\s+/gm, '• ').replaceAll('**', ''));
function size(bytes: number) {
  return (Math.max(0, bytes) / 1048576).toFixed(1) + ' MB';
}
</script>

<template>
  <section class="about">
    <header class="inline">
      <AppLogo width="52" height="52"/>
      <div class="grow">
        <h2>视频下载器</h2>
        <p class="muted">当前版本 v{{ appConfig.version }}　·　Windows x64</p>
      </div>
      <button class="button" :disabled="!desktop" @click="openAppLink('home')">
        GitHub 项目主页<SquareArrowOutUpRight :size="14"/>
      </button>
    </header>

    <section class="update-panel" :class="{available:showRelease}" aria-label="软件更新">
      <div class="inline spread">
        <div class="update-heading">
          <h3>软件更新</h3>
          <p v-if="checkingApp" role="status">正在检查 GitHub 最新正式版…</p>
          <p v-else-if="update.phase === 'current'" class="success-text" role="status">
            <CheckCircle2 :size="15"/>{{ version && version !== appConfig.version ? '当前版本较新，无需升级' : '已是最新版本' }}
          </p>
          <p v-else-if="showRelease" class="release-title" role="status">
            <Clock3 v-if="waiting" :size="16"/>
            <Download v-else-if="downloading" :size="16"/>
            <ShieldCheck v-else-if="installing" :size="16"/>
            {{ waiting ? '等待任务完成后升级至' : downloading ? '正在下载' : installing ? '正在安装' : '发现新版本' }} v{{ version }}
          </p>
          <p v-else-if="update.phase === 'error'" class="error-text" role="status">
            <CircleAlert :size="15"/>软件更新未完成
          </p>
          <p v-else>{{ desktop ? '从 GitHub 检查最新正式版' : '请在桌面版中检查软件更新' }}</p>
        </div>
        <div class="inline">
          <button v-if="canCheck || checkingApp" class="button" :class="{primary:!available}"
            :disabled="!desktop || appCommandPending || checkingApp" @click="updateApp('check')">
            <RefreshCw :size="15" :class="{spin:checkingApp}"/>{{ checkingApp ? '正在检查…' : '检查软件更新' }}
          </button>
          <button v-if="available" class="button primary" :disabled="appCommandPending" @click="updateApp('install')">
            <Download :size="16"/>立即升级
          </button>
          <button v-if="waiting" class="button" :disabled="appCommandPending" @click="updateApp('cancel')">取消等待</button>
        </div>
      </div>
      <p v-if="update.phase === 'current' && version" class="package">
        GitHub 最新正式版 v{{ version }}<template v-if="published">　·　{{ published }} 发布</template>
      </p>
      <p v-if="update.phase === 'error'" class="error-text break fine">{{ update.error || '请稍后重新检查软件更新。' }}</p>
      <div v-if="showRelease">
        <p class="package">
          <template v-if="published">{{ published }} 发布　·　</template>{{ update.kind === 'light' ? '精简升级包' : '完整安装包' }}<template v-if="update.total">　·　{{ size(update.total) }}</template>
        </p>
        <div v-if="downloading" class="download-state">
          <progress :value="updateProgress" max="100" aria-label="升级包下载进度"/>
          <div class="inline spread">
            <span>{{ size(update.received) }}<template v-if="update.total"> / {{ size(update.total) }}</template></span>
            <strong v-if="updateProgress != null">{{ updateProgress }}%</strong>
          </div>
        </div>
        <div v-else-if="available && notes" class="changes">
          <strong>更新内容</strong>
          <p class="break" tabindex="0">{{ notes }}</p>
        </div>
        <p class="notice">
          <ShieldCheck :size="15"/>
          <template v-if="installing">正在重启软件，请稍候…</template>
          <template v-else-if="waiting">任务结束后将自动升级并重启软件。你可以随时取消等待。</template>
          <template v-else>升级包通过签名验证后将自动安装并重启软件，保留设置和任务记录。</template>
        </p>
      </div>
      <div class="inline spread update-footer">
        <span v-if="checked">上次检查 {{ checked }}</span>
        <button class="link-button" :disabled="!desktop" @click="openAppLink('releases')">
          查看完整更新日志<ArrowUpRight :size="14"/>
        </button>
      </div>
    </section>

    <label class="setting">
      <span><strong>启动时自动检查软件更新</strong>
        <span class="fine">每天最多检查一次。发现新版时在左下角提示，点击升级后才会下载。</span>
      </span>
      <input type="checkbox" :checked="settings.auto_app_update" :disabled="saving || !desktop"
        aria-label="启动时自动检查软件更新" @change="setAutomatic">
    </label>

    <div class="resources">
      <button v-for="item in links" :key="item.key" :disabled="!desktop" @click="openAppLink(item.key)">
        <component :is="item.icon" :size="18"/>{{ item.title }}
        <component :is="item.key === 'licenses' ? ChevronRight : ArrowUpRight" :size="15"/>
      </button>
    </div>
  </section>
</template>

<style scoped>
.about header { padding: 19px 0 24px; gap: 15px; }
.about header > svg { filter: drop-shadow(0 4px 7px #3458ea21); }
.about header h2 { font-size: 20px; margin-bottom: 3px; }
.update-panel {
  background: var(--soft); border: 1px solid var(--line); border-radius: 13px;
  padding: 20px 21px 16px; font-size: 13px; color: var(--muted);
}
.update-panel.available { border-color: #dce5ff; background: #f5f8ff; }
.update-heading h3, .changes strong { color: #1c2840; }
.update-heading p { margin-top: 8px; display: flex; align-items: center; gap: 6px; font-size: 13px; }
.release-title { color: var(--accent); font-weight: 600; }
.package { margin-top: 8px; font-size: 12px; }
.changes { margin-top: 16px; border-top: 1px solid var(--line); padding-top: 14px; }
.changes p { margin-top: 6px; color: #465575; line-height: 1.8; max-height: 138px; overflow: auto; }
.notice { display: flex; align-items: center; gap: 6px; line-height: 1.7; font-size: 12px; margin-top: 16px; }
.notice svg { color: var(--green); }
.update-footer { margin-top: 16px; font-size: 12px; }
.update-footer .link-button { font-size: 12px; gap: 3px; }
.download-state { margin-top: 16px; font-size: 12px; }
.download-state progress { width: 100%; height: 7px; appearance: none; }
.download-state progress::-webkit-progress-bar { background: #e3eafd; border-radius: 7px; }
.download-state progress::-webkit-progress-value { background: var(--accent); border-radius: 7px; }
.download-state .inline { margin-top: 5px; }
.setting { padding: 22px 0; cursor: pointer; }
.setting .fine { display: block; margin-top: 5px; }
.resources { display: grid; grid-template-columns: repeat(3, minmax(0,1fr)); gap: 14px; margin-top: 20px; }
.resources button {
  display: flex; gap: 9px; align-items: center; padding: 14px;
  color: #465575; font-size: 13px; border-radius: 10px; border: 1px solid var(--line);
}
.resources button:hover:enabled { background: var(--soft); color: var(--accent); border-color: #c6d3fe; }
.resources svg:first-child { color: var(--accent); }
.resources svg:last-child { margin-left: auto; color: var(--muted); }
@media (max-width:700px) {
  .resources { grid-template-columns: 1fr; gap: 7px; }
  .about header { gap: 10px; }
  .update-panel { padding: 14px; }
}
</style>
