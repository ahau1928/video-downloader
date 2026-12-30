<script setup lang="ts">
import { ref, onMounted, onBeforeUnmount, computed, watch, defineAsyncComponent } from 'vue';
import { ArrowDownToLine, ArrowLeftRight, Settings, FolderOpen, Globe2, Plus, X, CheckCircle2, ChevronRight, TriangleAlert } from '@lucide/vue';
import { listen } from '@tauri-apps/api/event';
import appConfig from '../src-tauri/tauri.conf.json';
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
function revealFolder() {
  if (settings.output_dir) void openFolder(settings.output_dir);
  else void chooseDirectory().catch(showError);
}
onMounted(async () => {
  window.addEventListener('focus', refreshRoute);
  try {
    track(await initialize());
    if (desktop && !disposed) {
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
        <svg width="36" height="36" viewBox="0 0 36 36" aria-hidden="true">
          <defs><linearGradient id="logo" x1="0" y1="0" x2=".8" y2="1">
            <stop stop-color="#6698ff"/><stop offset="1" stop-color="#364feb"/>
          </linearGradient></defs>
          <rect width="36" height="36" rx="11" fill="url(#logo)"/>
          <path d="M11 11.6 17.9 18.5 25 11.6" fill="none" stroke="#a6c7ff" stroke-width="3.6" stroke-linejoin="round" stroke-linecap="round"/>
          <path d="M11 18.5 17.9 25.4 25 18.5" fill="none" stroke="white" stroke-width="3.6" stroke-linejoin="round" stroke-linecap="round"/>
        </svg>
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
        <div class="version">版本 {{ appConfig.version }}<span v-if="!desktop"> · 网页预览</span></div>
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
    <div v-if="message && messagePage === page" class="bottom-notice" aria-live="polite" role="status">
      <CheckCircle2 :size="17"/><span>{{ message }}</span>
      <button class="icon-button" aria-label="关闭提示" @click="message = ''"><X :size="16"/></button>
    </div>
  </div>
</template>
