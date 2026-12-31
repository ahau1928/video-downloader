<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue';
import { ArrowDownToLine, ChevronLeft, ChevronRight, ListChecks, ListPlus, ListVideo, LoaderCircle, TriangleAlert, X } from '@lucide/vue';
import { vDialog } from '../dialog';
import { biliHeld, frozenSettings, settings, snapshot } from '../store';
import { useBiliSeason, seasonNumber, type SeasonItem } from '../useBiliSeason';
import VideoThumbnail from './VideoThumbnail.vue';

const props = defineProps<{ url: string; quality: number | null; mode: string }>();
const emit = defineEmits<{done: []; busy:[value:boolean]}>();
const picking = ref(false);
const list = ref<HTMLElement>();
const { first,current,pageCount,loading,error,adding,stopped,waitingForRest,picked,nextPage,added,processed,
  visit,cancelRead,stop,downloadAll,downloadSelected } = useBiliSeason(props.url,
  () => ({...frozenSettings(),quality_height:props.quality,output_mode:props.mode}), () => emit('done'));

const rows = computed(() => current.value?.items || []);
const destination = computed(() => settings.output_dir.replace(/[\\/]+$/, '') + '\\' + (first.value?.folder || first.value?.name || ''));
const onPage = computed(() => rows.value.filter(row => picked.has(row.bvid)).length);
const allChecked = computed(() => !!rows.value.length && onPage.value === rows.value.length);
const missing = computed(() => {
  const p = current.value;
  if (!p) return 0;
  return Math.min(p.page_size,p.total - (p.page-1)*p.page_size) - rows.value.length;
});
const label = computed(() => {
  if (adding.value) return stopped.value ? '正在停止' : '停止添加';
  if (loading.value) return '取消读取';
  if (!first.value) return '重新读取';
  return processed.value ? '继续添加' : '下载全部';
});
const output = computed(() => {
  if (props.mode === 'audio') return '仅音频 · MP3';
  if (props.mode === 'subtitles') return '仅字幕 · SRT';
  const quality = props.quality ? '不超过 ' + props.quality + 'p' : '最高可用';
  return quality + (props.mode === 'compatible' ? ' · H.264 MP4' : ' · 原始画质');
});

function primary() {
  if (picking.value) return;
  if (loading.value || adding.value) stop();
  else if (!first.value) void visit(1);
  else void downloadAll();
}
function setChecked(row: SeasonItem, checked: boolean) {
  if (checked) picked.set(row.bvid,row);
  else picked.delete(row.bvid);
}
function togglePage() {
  const checked = !allChecked.value;
  rows.value.forEach(row => setChecked(row,checked));
}
function choosePage(event: Event) {
  const select = event.target as HTMLSelectElement;
  const target = Number(select.value);
  // Leave the old page selected until a successful response arrives.
  select.value = String(current.value?.page);
  void visit(target);
}
function duration(seconds: number | null) {
  if (!seconds) return '—';
  const mins = Math.floor(seconds / 60);
  const pad = (n:number) => String(n).padStart(2,'0');
  return (mins >= 60 ? Math.floor(mins/60) + ':' : '') + pad(mins%60) + ':' + pad(seconds%60);
}
function closePicker() {
  if (adding.value) return;
  cancelRead();
  error.value = '';
  picking.value = false;
}
watch(adding, value => emit('busy',value), {flush:'sync'});
watch(current, async () => { await nextTick(); list.value?.scrollTo(0,0); });
defineExpose({primary,label,loading,adding,stop});
</script>

<template>
  <div class="season-summary" aria-live="polite">
    <div class="season-icon">
      <LoaderCircle v-if="adding || loading" :size="23" class="spin"/>
      <TriangleAlert v-else-if="error" :size="22"/>
      <ListVideo v-else :size="25"/>
    </div>
    <div class="season-info">
      <div v-if="first" class="season-name">
        <strong :title="first.name">{{ first.name }}</strong><span>{{ first.total }} 条视频</span>
      </div>
      <strong v-else>{{ biliHeld ? '已暂停读取合集' : loading ? '正在读取 B 站合集目录…' : stopped ? '已停止读取合集' : '未能读取合集' }}</strong>
      <p v-if="waitingForRest">已添加 {{ added }} 条。保留当前链接，休息后将自动继续添加。</p>
      <p v-else-if="biliHeld && processed">已添加 {{ added }} 条，恢复后可点“继续添加”读取剩余页面。</p>
      <p v-else-if="error && !picking" role="alert" class="error-text">
        {{ processed ? '已添加 ' + added + ' 条，第 ' + nextPage + ' 页未完成。' : '' }}{{ error }}
      </p>
      <p v-else-if="adding || processed">
        {{ stopped ? '已停止添加' : '正在分批加入队列' }} · 已添加 {{ added }} 条，已处理 {{ processed }} / {{ first?.total }} 条
      </p>
      <p v-else-if="first" class="destination" :title="destination">自动创建合集文件夹 · 文件名保留原始序号</p>
      <p v-else>只读取标题和时长，选好视频后再解析下载地址。</p>
    </div>
    <button v-if="waitingForRest" class="button" @click="stop">停止添加</button>
    <button v-else-if="first && !adding && !processed" class="button" @click="picking=true; error=''">
      <ListChecks :size="17"/>选择视频
    </button>
  </div>

  <div v-if="picking && current && first" v-dialog class="modal-backdrop" @click.self="closePicker" @keydown.esc="closePicker">
    <section class="modal season-picker" role="dialog" aria-modal="true" aria-label="选择合集视频">
      <header>
        <div class="season-info">
          <h2>选择合集视频</h2>
          <div class="season-name"><span :title="first.name">{{ first.name }}</span> · 共 {{ first.total }} 条</div>
        </div>
        <button class="icon-button" :disabled="adding" aria-label="关闭" @click="closePicker"><X :size="19"/></button>
      </header>
      <div class="picker-bar">
        <label class="page-check">
          <input type="checkbox" :checked="allChecked" :indeterminate="!!onPage && !allChecked" :disabled="!!loading || adding || !rows.length" @change="togglePage">
          全选本页
        </label>
        <button class="link-button" :disabled="adding || !picked.size" @click="picked.clear()">清空已选</button>
        <div class="pages">
          <button aria-label="上一页" class="icon-button" :disabled="biliHeld || current.page===1 || !!loading || adding" @click="visit(current.page-1)"><ChevronLeft :size="17"/></button>
          <select :value="current.page" aria-label="合集页码" :disabled="biliHeld || !!loading || adding" @change="choosePage">
            <option v-for="n in pageCount" :key="n" :value="n">第 {{ n }} / {{ pageCount }} 页</option>
          </select>
          <button aria-label="下一页" class="icon-button" :disabled="biliHeld || current.page===pageCount || !!loading || adding" @click="visit(current.page+1)"><ChevronRight :size="17"/></button>
        </div>
      </div>
      <p v-if="biliHeld" class="picker-alert">{{ snapshot.bili_guard.blocked ? 'HTTP 412，B 站已暂停。请关闭选集，确认网站恢复后在下载页手动恢复。' : 'B 站休息中，结束后可继续翻页。' }}已选视频会保留。</p>
      <p v-else-if="error" role="alert" class="picker-alert error-text">{{ error }}</p>
      <p v-if="missing" class="picker-alert">本页有 {{ missing }} 条视频暂时不可用。</p>
      <div ref="list" class="season-items" :aria-busy="!!loading">
        <div class="page-loading" v-if="loading"><LoaderCircle class="spin" :size="18"/>正在读取第 {{ loading }} 页…</div>
        <label v-else v-for="row in rows" :key="row.position" class="season-row" :class="{chosen:picked.has(row.bvid)}">
          <input type="checkbox" :checked="picked.has(row.bvid)" :disabled="adding" @change="setChecked(row,!picked.has(row.bvid))">
          <span class="position">{{ seasonNumber(row.position, first.total) }}</span>
          <VideoThumbnail :source="row.cover" />
          <span class="row-title" :title="row.title">{{ row.title }}</span>
          <span class="duration">{{ duration(row.duration) }}</span>
        </label>
      </div>
      <footer>
        <div class="season-info">
          <strong>已选 {{ picked.size }} 条</strong>
          <p :title="destination">{{ output }} · 保留原始序号</p>
        </div>
        <button class="button" :disabled="!picked.size || adding || !!loading" @click="downloadSelected(false)"><ListPlus :size="16"/>仅加入队列</button>
        <button class="button primary" :disabled="biliHeld || !picked.size || adding || !!loading" @click="downloadSelected(true)">
          <ArrowDownToLine :size="16"/>下载所选
        </button>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.season-summary,.season-name,.picker-bar,.page-check,.pages,.page-loading,.season-picker footer { display:flex; align-items:center; gap:10px; }
.season-summary { margin:16px 20px 0; padding:14px 16px; gap:14px; background:var(--soft); border:1px solid var(--line); border-radius:12px; }
.season-icon { flex:none; width:42px; height:42px; display:grid; place-items:center; border-radius:11px; color:var(--accent); background:#e4ebff; }
.season-info { flex:1; min-width:0; line-height:1.5; }
.season-info p,.season-picker .season-name { font-size:12px; color:var(--muted); margin-top:4px; }
.season-name { white-space:nowrap; min-width:0; }
.season-name strong,.season-name span,.row-title { overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
.season-summary .season-name span { flex:none; border-radius:6px; padding:1px 7px; font-size:12px; font-weight:550; color:#3450c8; background:#e6edff; }
.season-picker { display:flex; flex-direction:column; width:min(710px,100%); height:min(680px,90vh); padding:0; overflow:hidden; }
.season-picker header { margin:0; padding:21px 22px 18px 24px; gap:15px; }
.season-picker .season-name { gap:6px; font-size:13px; }
.picker-bar { padding:8px 18px 8px 24px; background:var(--soft); border-block:1px solid var(--line); gap:18px; font-size:13px; }
.page-check { cursor:pointer; gap:12px; }
.pages { margin-left:auto; gap:5px; }
.pages select { padding:4px 8px; font-size:12px; }
.picker-alert { font-size:13px; padding:9px 24px; background:#fff5ed; }
.season-items { flex:1; min-height:0; overflow:auto; overscroll-behavior:contain; }
.season-row { display:grid; grid-template-columns:16px 32px 64px minmax(0,1fr) 62px; align-items:center; min-height:56px; padding:9px 24px; gap:12px; cursor:pointer; font-size:13px; border-bottom:1px solid #eef1f6; }
.season-row .thumbnail { width:64px; height:36px; border-radius:6px; }
.season-row:hover { background:var(--soft); }
.season-row.chosen { background:var(--tint); color:#2547c1; }
.position,.duration { font-size:12px; color:var(--muted); }
.duration { text-align:right; }
.page-loading { justify-content:center; height:100%; color:var(--muted); }
.season-picker footer { border-top:1px solid var(--line); padding:16px 24px; }
.season-picker footer strong { color:var(--accent); }
@media (max-width:680px) {
  .season-picker footer { flex-wrap:wrap; padding:12px; }
  .season-picker footer .season-info { flex-basis:100%; }
  .picker-bar { gap:6px; padding:8px 12px; }
  .season-row { padding-inline:12px; gap:7px; }
  .season-icon { display:none; }
}
</style>
