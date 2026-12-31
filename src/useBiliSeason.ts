import { computed, onBeforeUnmount, reactive, ref, shallowRef, watch } from 'vue';
import { command, notify, proxySettings, ready, snapshot } from './store';
import type { Settings } from './types';

export interface SeasonItem {
  bvid: string;
  position: number;
  title: string;
  cover: string | null;
  duration: number | null;
}
interface PageEntries {
  page: number;
  page_size: number;
  total: number;
  items: SeasonItem[];
}
interface DirectoryPage extends PageEntries {
  name: string;
  folder: string;
}

export function seasonNumber(position: number, total: number) {
  return String(position).padStart(Math.max(3, String(total).length), '0');
}

// This ID range is separate from the timestamps used by ordinary video previews.
let requestId = Number.MAX_SAFE_INTEGER;

export function useBiliSeason(url: string, plan: () => Settings, done: () => void) {
  const first = shallowRef<DirectoryPage>();
  const current = shallowRef<DirectoryPage>();
  const pages = new Map<number, DirectoryPage>();
  const pageCount = computed(() => first.value ? Math.ceil(first.value.total / first.value.page_size) : 0);
  const loading = ref(0);
  const error = ref('');
  const adding = ref(false);
  const stopped = ref(false);
  const picked = reactive(new Map<string, SeasonItem>());
  const nextPage = ref(1);
  const added = ref(0);
  const processed = ref(0);
  const submitted = new Set<string>();
  let savedPlan: Settings | undefined;
  let pending: number | undefined;
  let disposed = false;

  function cancelRead() {
    if (pending !== undefined) void command('cancel_preview', {id:pending}).catch(() => {});
    pending = undefined;
    loading.value = 0;
  }
  function stop() {
    stopped.value = true;
    cancelRead();
  }

  async function read(page: number) {
    const hit = pages.get(page);
    if (hit) return hit;
    const id = --requestId;
    pending = id;
    loading.value = page;
    try {
      const data = await command<PageEntries & Partial<DirectoryPage>>('bili_season_page', {url, page, id, network:proxySettings.value});
      if (pending !== id || disposed) return;
      // Series names come from a separate endpoint, requested only on page 1.
      const name = first.value?.name ?? data.name;
      const folder = first.value?.folder ?? data.folder;
      if (!name || !folder || data.page !== page || !data.total || !data.page_size ||
          (first.value && (data.total !== first.value.total || data.page_size !== first.value.page_size))) {
        throw Error('合集目录已变化，请清空链接后重新读取。');
      }
      const result = {...data, name, folder};
      pages.set(page,result);
      return result;
    } catch (e) {
      if (pending === id && !disposed) error.value = String(e);
    } finally {
      if (pending === id) {
        loading.value = 0;
        pending = undefined;
      }
    }
  }

  async function visit(page: number) {
    if (!ready.value || loading.value || adding.value || disposed) return;
    stopped.value = false;
    error.value = '';
    const data = await read(page);
    if (!data || disposed || stopped.value) return;
    if (page === 1) first.value = data;
    current.value = data;
  }
  watch(ready, enabled => {
    if (enabled && !first.value) void visit(1);
  }, {immediate:true});

  async function enqueue(rows: SeasonItem[], start: boolean, settings: Settings) {
    // Preserve the site-provided positions through sorting, selection and paging.
    // Only send the small directory fields. Image bytes and streams are lazy.
    const directory = first.value!;
    return command<number>('add_tasks', {request:{
      kind:'download', start, settings, metadata:null, video_format_id:null, audio_format_id:null,
      sources:rows.map(row => 'https://www.bilibili.com/video/' + row.bvid),
      titles:rows.map(row => row.title),
      season:{
        name:directory.name, total:directory.total,
        positions:rows.map(row => row.position),
        covers:rows.map(row => row.cover ?? null),
      },
    }});
  }
  function finish(count: number, total: number, start: boolean) {
    const target = !start ? '等待队列' : snapshot.paused ? '暂停的队列' : '下载队列';
    const skipped = total - count;
    notify(`已将 ${count} 条视频加入${target}` +
      (skipped ? `，跳过 ${skipped} 条重复或不可用视频` : ''), 'download');
    done();
  }

  async function downloadAll() {
    if (!first.value || adding.value || loading.value) return;
    adding.value = true;
    stopped.value = false;
    error.value = '';
    savedPlan ??= plan();
    try {
      while (nextPage.value <= pageCount.value && !stopped.value && !disposed) {
        const data = await read(nextPage.value);
        if (!data || stopped.value || disposed) return;
        const unique = new Map<string, SeasonItem>();
        for (const row of data.items) if (!unique.has(row.bvid)) unique.set(row.bvid,row);
        const rows = [...unique.values()].filter(row => !submitted.has(row.bvid));
        // Commit each page before requesting the next. Retrying resumes at the
        // first uncommitted page even if earlier jobs have already finished.
        if (rows.length) added.value += await enqueue(rows,true,savedPlan);
        rows.forEach(row => submitted.add(row.bvid));
        processed.value = Math.min(data.total,data.page * data.page_size);
        nextPage.value++;
      }
      if (!disposed && nextPage.value > pageCount.value) finish(added.value,first.value.total,true);
    } catch (e) {
      if (!disposed) {
        error.value = String(e);
        if (nextPage.value === 1) savedPlan = undefined;
      }
    } finally { adding.value = false; }
  }

  async function downloadSelected(start: boolean) {
    if (!picked.size || loading.value || adding.value || disposed) return;
    adding.value = true;
    error.value = '';
    const rows = [...picked.values()].sort((a,b) => a.position - b.position);
    const settings = plan();
    let count = 0;
    try {
      // Respect the queue's per-command limit for large cross-page selections.
      for (let offset = 0; offset < rows.length && !disposed; offset += 1000) {
        const group = rows.slice(offset,offset+1000);
        count += await enqueue(group,start,settings);
        group.forEach(item => picked.delete(item.bvid));
      }
      if (!disposed) finish(count,rows.length,start);
    } catch (e) {
      error.value = (count ? `已添加 ${count} 条，剩余选项已保留。` : '') + String(e);
    } finally { adding.value = false; }
  }

  onBeforeUnmount(() => { disposed = true; cancelRead(); });
  return { first, current, pageCount, loading, error, adding, stopped, picked, nextPage,
    added, processed, visit, cancelRead, stop, downloadAll, downloadSelected };
}
