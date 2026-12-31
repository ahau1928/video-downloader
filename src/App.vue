<script setup lang="ts">
import { ref, onMounted, onBeforeUnmount, computed, watch, defineAsyncComponent } from 'vue';
import { ArrowDownToLine, ArrowLeftRight, Settings, FolderOpen, Globe2, Plus, X, CheckCircle2, ChevronRight, TriangleAlert } from '@lucide/vue';
import { listen } from '@tauri-apps/api/event';
import appConfig from '../src-tauri/tauri.conf.json';
import { appBadge, appUpdate, startAppUpdates, appCommandPending, updateApp } from './appUpdate';
import { vDialog } from './dialog';
import AppLogo from './components/AppLogo.vue';
import DownloadPanel from './components/DownloadPanel.vue';
import TaskList from './components/TaskList.vue';
import {
  desktop, initialize, settings, snapshot, showError, openFolder, chooseDirectory,
  error, message, messagePage, activePage as page, openSettings, refreshRoute, ready,
  routeLabel, routeDescription, routeError,
} from './store';

const TranscodePanel = defineAsyncComponent(() => import('./components/TranscodePanel.vue'));
const SettingsPanel = defineAsyncComponent(() => import('./components/SettingsPanel.vue'));
const transcodePanel = ref<InstanceType<typeof TranscodePanel>>();
const visited = ref(new Set([page.value]));
const navigation = [
  { id: 'download', name: '视频下载', icon: ArrowDownToLine },
  { id: 'transcode', name: '视频转码', icon: ArrowLeftRight },
  { id: 'settings', name: '偏好设置', icon: Settings },
];
const title = computed(() => navigation.find(item => item.id === page.value)?.name);
const running = computed(() => snapshot.tasks.filter(t => t.status === 'running'));
const stops: (() => void)[] = [];
let disposed = false;
function track(stop: () => void) {
  if (disposed) stop();
  else stops.push(stop);
}
watch(page, value => {
  visited.value.add(value);
  window.scrollTo({ top: 0 });
});
function showAbout() {
  openSettings('about');
  window.scrollTo({ top: 0 });
}
function revealFolder() {
  if (settings.output_dir) void openFolder(settings.output_dir);
  else void chooseDirectory().catch(showError);
}
onMounted(async () => {
  window.addEventListener('focus', refreshRoute);
  try {
    track(await initialize());
    if (desktop && !disposed) {
      void startAppUpdates().then(track).catch(showError);
      track(await listen<{ paths: string[] }>('tauri://drag-drop', e => {
        if (page.value === 'transcode') void transcodePanel.value?.addPaths(e.payload.paths);
      }));
    }
  } catch (e) { showError(e); }
});
onBeforeUnmount(() => {
  disposed = true;
  stops.forEach(stop => stop());
  window.removeEventListener('focus', refreshRoute);
});
</script>

<template>
  <div class="app-shell">
    <aside class="sidebar">
      <div class="brand">
        <AppLogo/>
        <strong>视频下载器</strong>
      </div>
      <nav aria-label="主导航">
        <button v-for="item in navigation" :key="item.id" :class="{ active: page === item.id }"
          :aria-current="page === item.id ? 'page' : undefined" @click="page = item.id">
          <component :is="item.icon" :size="19"/>
          <span>{{ item.name }}</span>
          <small v-if="running.some(t => t.kind === item.id)">{{ running.filter(t => t.kind === item.id).length }}</small>
        </button>
      </nav>
      <div class="side-bottom">
        <button class="side-folder" @click="revealFolder" :disabled="!ready" :title="settings.output_dir || '打开下载目录'">
          <FolderOpen :size="18"/>下载目录<ChevronRight :size="14"/>
        </button>
        <button class="version" title="关于与软件更新" @click="showAbout">
          <span>版本 {{ appConfig.version }}</span>
          <span v-if="appBadge" class="version-badge">{{ appBadge }}</span>
          <span v-else-if="!desktop">网页预览</span>
          <ChevronRight v-else :size="14"/>
        </button>
      </div>
    </aside>

    <main>
      <header class="page-header">
        <h1>{{ title }}</h1>
        <button v-if="page === 'download'" class="button network" :title="routeDescription + ' · 点击更改网络设置'"
          @click="openSettings('network')">
          <TriangleAlert v-if="routeError && settings.proxy_mode === 'system'" :size="16"/>
          <Globe2 v-else :size="16"/>
          {{ routeLabel }}<ChevronRight :size="14"/>
        </button>
        <button v-if="page === 'transcode'" class="button primary" :disabled="!transcodePanel || !ready"
          @click="transcodePanel?.chooseFiles()"><Plus :size="16"/>添加文件</button>
      </header>
      <div v-if="error || snapshot.persistence_error" class="alert error" role="alert">
        <span class="break">{{ error || snapshot.persistence_error }}</span>
        <button v-if="error" class="icon-button" aria-label="关闭错误提示" @click="error = ''"><X :size="17"/></button>
      </div>
      <section v-show="page === 'download'" class="download-page">
        <DownloadPanel/>
        <TaskList kind="download"/>
      </section>
      <section v-if="visited.has('transcode') && ready" v-show="page === 'transcode'">
        <TranscodePanel ref="transcodePanel"/>
        <TaskList kind="transcode"/>
      </section>
      <section v-if="visited.has('settings') && ready" v-show="page === 'settings'" class="settings-view">
        <SettingsPanel/>
      </section>
    </main>
    <div v-if="appUpdate.phase === 'busy' && !appCommandPending" v-dialog class="modal-backdrop"
      @click.self="updateApp('cancel')" @keydown.esc="updateApp('cancel')">
      <section class="modal" role="dialog" aria-modal="true" aria-labelledby="upgrade-confirm">
        <h2 id="upgrade-confirm">当前有 {{ appUpdate.busy }} 项任务正在处理</h2>
        <p class="muted">升级会重启软件。可以等任务完成，或暂停下载和转码后升级。解析或工具更新完成后才会安装。</p>
        <p class="fine">暂停的任务会保留在队列中，重启后可手动继续。转码可能需要从头开始。</p>
        <footer class="modal-actions">
          <button class="button quiet" @click="updateApp('cancel')">稍后提醒</button>
          <button class="button" @click="updateApp('pause')">暂停任务并升级</button>
          <button class="button primary" @click="updateApp('wait')">任务完成后升级</button>
        </footer>
      </section>
    </div>
    <div v-if="message && messagePage === page" class="bottom-notice" aria-live="polite" role="status">
      <CheckCircle2 :size="17"/><span>{{ message }}</span>
      <button class="icon-button" aria-label="关闭提示" @click="message = ''"><X :size="16"/></button>
    </div>
  </div>
</template>
