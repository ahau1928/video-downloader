<script setup lang="ts">
import { vDialog } from '../dialog';
import {computed,ref,watch,nextTick} from 'vue';
import {FolderOpen,X,Pause,Play,CheckCircle2,CircleAlert,Trash2,RefreshCw,Search,Layers} from '@lucide/vue';
import {snapshot,biliBlocked,heldByBili,action,label,openFolder,command,showError,notify,ready,openSettings} from '../store';
import {codecLabel} from '../formats';
import {seasonNumber} from '../useBiliSeason';
import VideoThumbnail from './VideoThumbnail.vue';
import type {Task} from '../types';
const props=defineProps<{kind:string}>();
const filter=ref('all'),detailId=ref<string|null>(null),conflictId=ref<string|null>(null),removeId=ref<string|null>(null);
const clearing=ref(false),busy=ref(false);
const selected=computed(()=>snapshot.tasks.find(t=>t.id===detailId.value));
const conflict=computed(()=>snapshot.tasks.find(t=>t.id===conflictId.value&&t.status==='awaiting_name'));
const tasks=computed(()=>snapshot.tasks.filter(t=>t.kind===props.kind));
const query = ref(''), searching = ref(false), limit = ref(50);
const searchInput = ref<HTMLInputElement>();
async function toggleSearch() {
  searching.value = !searching.value;
  query.value = '';
  await nextTick();
  searchInput.value?.focus();
}
const inProgress = (t: Task) => ['running','pausing','paused'].includes(t.status);
const active = (t: Task) => inProgress(t) || ['queued','waiting','interrupted','awaiting_name'].includes(t.status);
const waiting = computed(() => tasks.value.filter(t => ['waiting','interrupted'].includes(t.status) && !biliBlocked(t)).length);
const filters = computed(() => [
  { id: 'all', name: '全部任务', count: tasks.value.length },
  { id: 'active', name: '进行中', count: tasks.value.filter(active).length },
  { id: 'done', name: '已完成', count: completed.value },
  { id: 'error', name: '失败', count: failed.value },
]);
const filtered = computed(() => {
  const text = query.value.trim().toLowerCase();
  const matches = tasks.value.filter(t =>
    (filter.value === 'all' || (filter.value === 'active' ? active(t) : t.status === filter.value)) &&
    (!text || taskTitle(t).toLowerCase().includes(text) || t.season?.name.toLowerCase().includes(text) || t.source.toLowerCase().includes(text))
  );
  if (props.kind !== 'download') return matches.reverse();
  // Keep the current transfers in view even for a collection larger than the
  // visible row limit. Queue order comes from the dispatcher, history is newest first.
  const running: Task[] = [], pending: Task[] = [], waiting: Task[] = [], history: Task[] = [];
  for (const task of matches) {
    if (inProgress(task)) running.push(task);
    else if (task.status === 'queued') pending.push(task);
    else if (active(task)) waiting.push(task);
    else history.push(task);
  }
  return running.concat(pending, waiting, history.reverse());
});
const visible = computed(() => filtered.value.slice(0, limit.value));
watch([filter,query], () => limit.value = 50);
watch(() => tasks.value.length, (total, prev) => {
  if (total === 0 || total > prev) {
    filter.value = 'all';
    query.value = '';
    searching.value = false;
    limit.value = 50;
  }
});
const completed=computed(()=>tasks.value.filter(t=>t.status==='done').length);
const failed=computed(()=>tasks.value.filter(t=>t.status==='error').length);
const clearable=computed(()=>tasks.value.filter(t=>['done','error','cancelled'].includes(t.status)).length);
const dispatchWork=computed(()=>snapshot.tasks.some(t=>['running','pausing','paused','queued'].includes(t.status)));
const pendingConflict=computed(()=>tasks.value.find(t=>t.status==='awaiting_name')?.id);
watch(pendingConflict,id=>{if(id)conflictId.value=id},{immediate:true});
function taskTitle(t: Task) {
  return t.season ? seasonNumber(t.season.position,t.season.total) + ' - ' + t.title : t.title;
}
function meta(t:Task){
 if(t.kind==='transcode'){const o=t.settings.transcode;return o?`${o.codec==='h265'?'H.265':'H.264'} · ${o.mode==='size'?`${o.target_mb} MB`:`CRF ${o.codec==='h265'?o.crf_h265:o.crf_h264}`} · ${(t.output?.container||o.container).toUpperCase()}`:'本地转码'}
 if(t.settings.output_mode==='subtitles')return 'SRT 字幕 · '+({en:'英文',zh:'中文',bilingual:'中英双语'} as Record<string,string>)[t.settings.subtitles.language];
 const f=t.metadata?.formats.find(f=>f.format_id===t.video_format_id);
 return [t.metadata?.extractor,t.output?.container.toUpperCase()||({original:'原始画质',compatible:'H.264 MP4',audio:'MP3'} as Record<string,string>)[t.settings.output_mode],t.settings.output_mode==='audio'?'':f?.height?`${f.height}p`:t.settings.quality_height?`不超过 ${t.settings.quality_height}p`:'自动画质',t.output?.selected_vcodec?codecLabel(t.output.selected_vcodec):f?codecLabel(f.vcodec):''].filter(Boolean).join(' · ')
}
const retryable = computed(() => tasks.value.some(t => t.status === 'error' && !heldByBili(t)));
async function retryAll() {
  for (const task of tasks.value) {
    if (task.status === 'error' && !heldByBili(task)) await action(task.id,'retry');
  }
}
async function clearList(){try{const count=await command<number>('clear_tasks',{kind:props.kind});notify(`已清除 ${count} 条记录，文件已保留`,props.kind);clearing.value=false}catch(e){showError(e)}}
async function resolveName(choice:string){if(!conflict.value||busy.value)return;busy.value=true;try{await command('task_action',{id:conflict.value.id,action:choice});conflictId.value=null}catch(e){showError(e)}finally{busy.value=false}}
function remove(t:Task){if(['running','pausing'].includes(t.status))removeId.value=t.id;else void action(t.id,'remove')}
async function cancelAndRemove(){if(!removeId.value)return;busy.value=true;const id=removeId.value;try{
 await command('task_action',{id,action:'cancel'});
 for(let i=0;i<100;i++){if(!['running','pausing'].includes(snapshot.tasks.find(t=>t.id===id)?.status||'')){await command('task_action',{id,action:'remove'});removeId.value=null;return}await new Promise(r=>setTimeout(r,100))}
 throw new Error('正在停止任务，请稍后再次移除。');
}catch(e){showError(e)}finally{busy.value=false}}
</script>
<template>
<section class="queue" :aria-label="kind === 'download' ? '下载任务列表' : '转码任务列表'">
  <div class="queue-toolbar">
    <div class="tabs" aria-label="按状态筛选">
      <button v-for="f in filters" :key="f.id" :class="{ active: filter === f.id }" :aria-pressed="filter===f.id" @click="filter=f.id">
        {{ f.name }}<span v-if="f.count || f.id === 'all'">{{f.count}}</span>
      </button>
    </div>
    <div class="inline queue-buttons">
      <button class="icon-button" title="搜索任务" aria-label="搜索任务" v-if="tasks.length" :aria-expanded="searching"
        @click="toggleSearch"><Search :size="17"/></button>
      <button class="button quiet" v-if="failed" :disabled="!retryable" @click="retryAll"><RefreshCw :size="14"/>重试失败</button>
      <button class="button quiet" :disabled="!clearable" @click="clearing = true" title="只清除已结束的记录">
        <Trash2 :size="15"/>清除记录
      </button>
      <button class="button" :disabled="!dispatchWork && !snapshot.paused" title="同时控制下载与转码，恢复后未完成的转码会重新开始"
        @click="action('', snapshot.paused ? 'resume_paused' : 'pause')">
        <Play v-if="snapshot.paused" :size="15"/><Pause v-else :size="15"/>{{snapshot.paused ? '继续队列' : '暂停队列'}}
      </button>
      <button class="button primary" v-if="waiting" :disabled="snapshot.paused" @click="action(kind,'start_waiting')">
        <Play :size="15"/>开始等待任务 ({{ waiting }})
      </button>
    </div>
  </div>
  <div class="task-search" v-if="searching">
    <Search :size="16"/><input type="search" ref="searchInput" v-model="query" placeholder="搜索任务名称或链接" aria-label="搜索任务名称或链接" @keydown.esc="toggleSearch">
    <button class="link-button" @click="toggleSearch">收起</button>
  </div>
  <div v-if="snapshot.paused" class="pause-note"><Pause :size="15"/>下载和转码队列已暂停。继续后，等待手动开始的任务仍保留在队列中。</div>
  <div class="task-list">
    <div v-if="!filtered.length" class="empty">
      <img v-if="!tasks.length && !query" src="/empty-tray.svg" width="178" height="126" alt="">
      <Search v-else :size="30"/>
      <strong v-if="!ready">正在读取任务…</strong>
      <strong v-else-if="tasks.length || query">没有符合条件的任务</strong>
      <strong v-else>{{kind==='download' ? '暂无下载任务' : '暂无转码任务'}}</strong>
      <button v-if="tasks.length || query" class="link-button" @click="query=''; filter='all'">查看全部任务</button>
      <span v-else-if="ready">{{kind==='download' ? '粘贴视频链接，或批量添加多个链接' : '添加本地视频并选择转码参数'}}</span>
    </div>
    <article v-for="task in visible" :key="task.id" class="task-row">
      <VideoThumbnail :source="task.season?.cover || task.metadata?.thumbnail"/>
      <div class="task-copy">
        <button :title="taskTitle(task)" @click="detailId=task.id">{{taskTitle(task)}}</button>
        <span>{{meta(task)}}</span>
      </div>
      <div class="task-progress">
        <div :class="['stage',task.status,{'bili-pending':task.status==='queued' && heldByBili(task)}]">
          <button v-if="task.status==='error'" class="status-label" @click="detailId=task.id"><CircleAlert :size="15"/>{{ label(task) }}</button>
          <span v-else class="status-label">
            <Pause v-if="task.status==='paused' || (task.status==='queued' && heldByBili(task))" :size="14"/>
            <CheckCircle2 v-if="task.status==='done'" :size="15"/>{{label(task)}}
          </span>
          <span v-if="inProgress(task)">{{Math.round(task.percent)}}%</span>
        </div>
        <progress v-if="inProgress(task)" :value="task.percent" max="100" :aria-label="task.stage"/>
        <small v-if="task.status==='running'">{{[task.speed,task.eta ? '剩余 ' + task.eta : ''].filter(Boolean).join(' · ')}}</small>
        <button v-if="task.status==='error'" class="failure-reason" @click="detailId=task.id">查看原因</button>
      </div>
      <div class="row-actions">
        <button v-if="task.status==='awaiting_name'" class="button quiet" @click="conflictId=task.id">选择文件名</button>
        <button v-else class="button quiet" @click="detailId=task.id">详情</button>
        <button v-if="['error','cancelled','interrupted'].includes(task.status)" class="button quiet" :disabled="heldByBili(task)" @click="action(task.id,'retry')">{{task.subtitle_pending ? '重试字幕' : task.downloaded ? '重试转码' : '重试'}}</button>
        <button v-if="task.status==='waiting'" class="icon-button" title="开始此任务" aria-label="开始此任务" :disabled="snapshot.paused || biliBlocked(task)" @click="action(task.id,'start')"><Play :size="16"/></button>
        <button v-if="task.status==='done' && task.output" class="icon-button" title="打开文件夹" aria-label="打开文件夹" @click="openFolder(task.output!.output_path)"><FolderOpen :size="17"/></button>
        <button class="icon-button remove-task" :aria-label="'移除任务 ' + taskTitle(task)" title="移除记录，保留文件" @click="remove(task)"><X :size="16"/></button>
      </div>
    </article>
    <button v-if="filtered.length > visible.length" class="load-more link-button" @click="limit+=50">再显示 {{Math.min(50,filtered.length-visible.length)}} 项</button>
  </div>
  <footer class="queue-footer">
    <span><CheckCircle2 :size="14"/>已完成 {{ completed }} / {{ tasks.length }}<template v-if="failed"> · {{failed}} 项失败</template></span>
    <button v-if="kind==='download'" class="link-button" @click="openSettings('general')" title="调整同时下载数量"><Layers :size="14"/>同时下载 {{snapshot.settings.concurrency}} 项</button>
    <span v-else>同时转码 1 项</span>
  </footer>
</section>
<div v-dialog class="modal-backdrop" v-if="selected" @click.self="detailId=null" @keydown.esc="detailId=null"><section class="modal detail" role="dialog" aria-modal="true" aria-label="任务详情"><header><h2>任务详情</h2><button class="icon-button" aria-label="关闭" @click="detailId=null"><X :size="20"/></button></header><h3>{{taskTitle(selected)}}</h3><p v-if="selected.season" class="muted break">合集目录　{{selected.settings.output_dir}}</p><p class="muted break">{{selected.source}}</p><dl><dt>状态</dt><dd>{{label(selected)}}</dd><dt>创建时间</dt><dd>{{new Date(selected.created*1000).toLocaleString()}}</dd><dt>源文件</dt><dd>{{selected.settings.keep_source?'保留':'成功转码后删除'}}</dd><dt>保存目录</dt><dd class="break">{{selected.kind==='transcode'?(selected.settings.batch_output_dir||'原文件所在目录'):selected.settings.output_dir}}</dd><dt v-if="selected.output">输出文件</dt><dd v-if="selected.output" class="break">{{selected.output.output_path}}</dd></dl><div v-if="selected.error" class="alert error break">{{selected.error}}</div><details v-if="selected.output||selected.downloaded"><summary>查看处理日志</summary><pre>{{selected.output?.log||selected.downloaded?.log}}</pre></details><footer class="modal-actions"><button v-if="selected.output||selected.downloaded" class="button" @click="openFolder((selected.output||selected.downloaded)!.output_path)">打开文件夹</button><button v-if="['running','pausing','paused','queued','waiting'].includes(selected.status)" class="button" @click="action(selected.id,'cancel')">取消任务</button><button v-else class="button" @click="action(selected.id,'remove');detailId=null">移除记录</button><button class="button primary" v-if="['error','cancelled','interrupted'].includes(selected.status)" :disabled="heldByBili(selected)" @click="action(selected.id,'retry');detailId=null">{{selected.subtitle_pending?'仅重试字幕':selected.downloaded?'仅重试转码':'重试任务'}}</button></footer><p class="fine">移除记录不会删除已下载文件。</p></section></div>
<div v-if="conflict?.name_conflict" v-dialog class="modal-backdrop"><section class="modal" role="dialog" aria-modal="true" aria-label="文件名重复"><h2>已有同名视频</h2><p class="muted">原文件会保留。是否为这次下载添加分辨率后缀（按设置附带编码）？</p><p class="fine break">已有文件：{{conflict.name_conflict.existing}}</p><div class="output-plan break">建议名称：{{conflict.name_conflict.suggested.split(/[\\/]/).pop()}}</div><footer class="modal-actions"><button class="button quiet" :disabled="busy" @click="resolveName('cancel')">取消下载</button><button class="button" :disabled="busy" @click="resolveName('name_number')">不加后缀，自动编号</button><button class="button primary" :disabled="busy" @click="resolveName('name_suffix')">添加后缀并继续</button></footer></section></div>
<div v-if="clearing" v-dialog class="modal-backdrop" @click.self="clearing=false" @keydown.esc="clearing=false"><section class="modal" role="dialog" aria-modal="true" aria-label="清除列表"><h2>清除已结束的任务记录？</h2><p>将清除 {{clearable}} 条已完成、失败或取消的记录。保留下载文件及尚未结束的任务。</p><footer class="modal-actions"><button class="button" @click="clearing=false">返回</button><button class="button primary" @click="clearList">清除记录</button></footer></section></div>
<div v-if="removeId" v-dialog class="modal-backdrop" @keydown.esc="removeId=null"><section class="modal" role="dialog" aria-modal="true" aria-label="取消并移除任务"><h2>取消并移除正在运行的任务？</h2><p>已下载的文件不会删除。</p><footer class="modal-actions"><button class="button" :disabled="busy" @click="removeId=null">返回</button><button class="button primary" :disabled="busy" @click="cancelAndRemove">取消并移除</button></footer></section></div>
</template>
