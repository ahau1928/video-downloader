<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { Braces, CheckCircle2, ChevronDown, Download, Film, FolderOpen, RefreshCw, RotateCcw } from '@lucide/vue';
import { vDialog } from '../dialog';
import {
  activePage, command, desktop, openSettings, saveSettings, settings, settingsTab, showError, toolsMessage,
} from '../store';
import type { Environment } from '../types';
import { toolState, type ToolReport } from '../toolVersions';

const items = [
  { id:'yt-dlp', key:'yt_dlp', name:'yt-dlp', icon:Download, origin:'yt-dlp 官方 GitHub，包含 EJS 挑战脚本' },
  { id:'ffmpeg', key:'ffmpeg', name:'FFmpeg / FFprobe', icon:Film, origin:'FFmpeg 官网列出的 Gyan Windows 构建' },
  { id:'deno', key:'deno', name:'Deno', icon:Braces, origin:'Deno 官方 GitHub，用于解析 YouTube 视频' },
] as const;
const environment = ref<Environment>();
const reports = ref<ToolReport[]>([]);
const checking = ref(false);
const working = ref('');
const rollback = ref(false);
const expanded = ref('');
const saving = ref(false);
const failed = ref(false);
const disabled = computed(() => !desktop || !!working.value || checking.value);
const visible = computed(() => activePage.value === 'settings' && settingsTab.value === 'tools');
const tools = computed(() => items.map(item => {
  const env = environment.value?.[item.key];
  const probe = item.key === 'ffmpeg' ? environment.value?.ffprobe : undefined;
  const report = reports.value.find(r => r.name === item.id);
  return { ...item, env, probe, report, ...toolState(env, report, probe) };
}));

let revision = 0;
async function check() {
  if (!desktop) return false;
  const request = ++revision;
  checking.value = true;
  try {
    const next = await command<Environment>('check_environment');
    if (request !== revision) return false;
    const previous = environment.value;
    environment.value = next;
    if (!working.value && previous && items.some(t => previous[t.key]?.version !== next[t.key]?.version)) {
      toolsMessage.value = '已刷新当前使用的工具版本';
    }
    return true;
  } catch (e) {
    if (request === revision) {
      reports.value = [];
      environment.value = undefined;
      toolsMessage.value = '无法确认当前工具版本，请重新检查运行环境';
      failed.value = true;
      showError(e);
    }
    return false;
  } finally {
    if (request === revision) checking.value = false;
  }
}
watch(visible, shown => {
  if (shown && !working.value && !checking.value) void check();
}, {immediate:true});
watch(toolsMessage, text => {
  failed.value = text.includes('未完成');
  if (text.includes('自动更新检查完成')) {
    // Ignore any environment probe that began before automatic activation.
    ++revision;
    checking.value = false;
    reports.value = [];
    if (visible.value) void check();
    else environment.value = undefined;
  }
}, {flush:'sync'});

async function setAutomatic(event: Event) {
  const previous = settings.auto_update;
  settings.auto_update = (event.target as HTMLInputElement).checked;
  saving.value = true;
  try { await saveSettings(); }
  catch (e) { settings.auto_update = previous; showError(e); }
  finally { saving.value = false; }
}

async function manage(action: 'check' | 'update' | 'rollback', only = 'all') {
  if (disabled.value) return;
  rollback.value = false;
  working.value = action === 'update' ? only : action;
  toolsMessage.value = action === 'check' ? '正在检查工具更新…' :
    action === 'rollback' ? '正在恢复上一工具版本…' : '正在下载并校验工具…';
  try {
    const result = await command<ToolReport[] | {activated?: boolean}>('manage_tools', { action, only });
    if (!await check()) return;
    if (Array.isArray(result)) {
      reports.value = [...reports.value.filter(old => !result.some(next => old.name === next.name)), ...result];
      const states = tools.value.filter(t => result.some(r => r.name === t.id)).map(t => t.phase);
      const updated = states.filter(s => s === 'updated').length;
      const available = states.filter(s => s === 'available').length;
      if (states.includes('inactive') || states.includes('broken')) {
        toolsMessage.value = '部分工具未能正常启用，请检查运行环境';
        failed.value = true;
      } else if (updated) toolsMessage.value = '已更新并启用 ' + updated + ' 项工具';
      else if (available) toolsMessage.value = available + ' 项工具可更新';
      else if (states.includes('custom')) toolsMessage.value = '无法比较部分版本，已保留当前工具';
      else if (!states.length || states.includes('ready')) toolsMessage.value = '工具版本已变化，请重新检查更新';
      else toolsMessage.value = '当前使用的工具无需更新';
    } else {
      reports.value = [];
      toolsMessage.value = action === 'rollback' ? '已恢复上一工具版本' : '已启用下载好的工具';
    }
  } catch (e) {
    reports.value = [];
    toolsMessage.value = String(e);
    failed.value = true;
  } finally { working.value = ''; }
}
</script>

<template>
  <section class="tools-panel">
    <label class="setting">
      <span><strong>自动更新下载工具</strong>
        <span class="fine">启动时检查，空闲时切换到新版工具。已有任务不受影响。</span>
      </span>
      <input type="checkbox" aria-label="自动更新下载工具" :checked="settings.auto_update"
        :disabled="saving || !desktop" @change="setAutomatic">
    </label>

    <article v-for="tool in tools" :key="tool.id" class="tool-row">
      <div class="tool-icon"><component :is="tool.icon" :size="20"/></div>
      <div>
        <div class="inline">
          <strong>{{ tool.name }}</strong>
          <span class="tool-current"><template v-if="tool.healthy">当前使用 </template><span class="tool-version">{{ tool.version || (checking ? '检测中…' : '待检测') }}</span></span>
          <span v-if="tool.status" class="success-text" :class="{'error-text': !tool.healthy || tool.phase==='inactive', 'highlight': tool.attention}">
            <CheckCircle2 v-if="tool.healthy && !tool.attention" :size="14"/>
            {{ tool.status }}
          </span>
        </div>
        <p class="inline tool-meta">
          <span v-if="tool.env?.source">{{ tool.env.source }}</span>
          <button class="link-button" :aria-expanded="expanded === tool.id"
            @click="expanded = expanded === tool.id ? '' : tool.id">
            {{ expanded === tool.id ? '收起详情' : '版本详情' }}<ChevronDown :size="13"/>
          </button>
        </p>
        <p class="error-text break" v-if="tool.error">{{ tool.error }}</p>
      </div>
      <div class="inline controls">
        <button class="icon-button" :disabled="!desktop || !tool.env" title="打开所在目录"
          :aria-label="tool.name + ' 打开所在目录'" @click="command('open_tool_folder',{tool:tool.id}).catch(showError)">
          <FolderOpen :size="17"/>
        </button>
        <button class="button" :disabled="disabled" @click="manage('update',tool.id)">
          {{ working === tool.id ? '更新中…' : '更新' }}
        </button>
      </div>
      <div v-if="expanded === tool.id" class="version-detail">
        <p v-if="tool.env?.source === '安装目录'">当前使用安装目录中的工具。独立更新后，原文件将保留为备用。</p>
        <p v-else-if="tool.env?.bundled_version">安装目录备用版本 {{ tool.env.bundled_version }}。更新工具时只切换使用中的版本，备用文件保持不变。</p>
        <p v-if="tool.report">上游发布版本 {{ tool.report.version }}</p>
        <p>{{ tool.origin }}</p>
        <p class="break" v-if="tool.env?.version">{{ tool.env.version }}</p>
        <p class="break" v-if="tool.probe?.version">{{ tool.probe.version }}</p>
      </div>
    </article>

    <div class="setting">
      <div>
        <strong>保留上一工具版本</strong>
        <p>新工具通过校验后才启用。如果遇到兼容问题，可以恢复上次更新前的工具。</p>
      </div>
      <button class="button quiet" :disabled="disabled" @click="rollback=true">
        <RotateCcw :size="15"/>恢复上一工具版本
      </button>
    </div>
    <div class="inline">
      <button class="button" :disabled="disabled" @click="manage('check')">
        <RefreshCw :size="15" :class="{spin:working==='check'}"/>检查工具更新
      </button>
      <button class="button primary" :disabled="disabled" @click="manage('update')">
        {{ working === 'all' ? '正在更新…' : '更新全部工具' }}
      </button>
      <button class="button quiet" :disabled="disabled" @click="check">
        {{ checking ? '正在检测…' : '检查运行环境' }}
      </button>
    </div>
    <p v-if="toolsMessage" class="tool-message break" :class="{'error-text':failed}" role="status">{{ toolsMessage }}</p>
    <p class="fine">
      此处只管理下载工具。<button class="link-button" @click="openSettings('about')">前往「关于」检查软件更新</button>
    </p>

    <div v-if="rollback" v-dialog class="modal-backdrop" @click.self="rollback=false" @keydown.esc="rollback=false">
      <section class="modal" role="dialog" aria-modal="true" aria-label="恢复上一工具版本">
        <h2>恢复上次更新前的工具？</h2>
        <p class="muted">此操作会切换已启用的下载工具，软件版本保持不变。</p>
        <p v-if="settings.auto_update" class="fine">如需保留旧版本，请关闭自动更新下载工具。</p>
        <footer class="modal-actions">
          <button class="button" @click="rollback=false">取消</button>
          <button class="button primary" :disabled="disabled" @click="manage('rollback')">确认恢复</button>
        </footer>
      </section>
    </div>
  </section>
</template>

<style scoped>
label.setting { cursor: pointer; }
.setting .fine { display: block; margin-top: 5px; }
.tool-row { padding-block: 19px; }
.tool-current { font-size: 12px; color: var(--muted); overflow-wrap: anywhere; }
.tool-version { font-size: 13px; color: #465575; font-variant-numeric: tabular-nums; }
.tool-row .highlight { color: var(--accent); }
.tool-row .tool-meta { gap: 12px; }
.tool-meta span + button { border-left: 1px solid var(--border); padding-left: 12px; }
.link-button { font-size: 12px; gap: 3px; }
.link-button[aria-expanded="true"] svg { transform: rotate(180deg); }
.version-detail { grid-column: 2 / -1; padding: 8px 14px 12px; background: var(--soft); border-radius: 10px; }
.controls { gap: 6px; }
@media (max-width:700px) {
  .controls { grid-column: 2; }
  .version-detail { grid-column: 1 / -1; }
}
</style>
