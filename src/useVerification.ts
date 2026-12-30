import { computed, nextTick, onBeforeUnmount, ref, watch, type Ref } from 'vue';
import {
  command, heldByYouTube, notify, settings, showError, snapshot, verificationNeeded,
  verificationReady, youtube,
} from './store';
import { isYouTubeLink } from './links';
import type { Task } from './types';

type Target = { url: string; revision: number; taskId?: string; automatic: boolean };
type Request = Target & { id: string };
const OPEN_COOLDOWN = 60_000;

export function useVerification(
  url: Ref<string>, previewId: Ref<number | undefined>, held: Ref<boolean>, waiting: Ref<Task[]>,
  analyze: (force?: boolean, retry?: boolean, revision?: number, onVerified?: () => Promise<void>) => Promise<void>,
  download: () => Promise<void>,
) {
  const request = ref<Request>();
  const starting = ref<Target>();
  const opening = computed(() => !!starting.value);
  const retryBusy = ref(false);
  const cooldown = ref(false);
  let lastOpen = -Infinity;
  let handledRevision = -1;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const matches = (r: Target) => {
    const status = youtube.value;
    if (status.reason !== 'verify' || status.revision !== r.revision || status.retrying) return false;
    if (r.automatic && (!settings.auto_open_youtube || snapshot.paused)) return false;
    if (!r.taskId) return held.value && url.value.trim() === r.url;
    return !snapshot.paused && snapshot.tasks.some(t =>
      t.id === r.taskId && t.source === r.url && heldByYouTube(t));
  };
  function cancelSync() {
    starting.value = undefined;
    clearTimeout(timer);
    const r = request.value;
    request.value = undefined;
    if (r) void command('cancel_youtube_sync', {id:r.id}).catch(showError);
  }
  async function openTarget(target: Target) {
    if (opening.value || retryBusy.value || request.value || !matches(target)) return;
    starting.value = target;
    cooldown.value = false;
    const current = starting.value;
    try {
      const id = await command<string|null>('open_youtube', {
        url: target.url, ...(target.automatic ? {revision:target.revision} : {}),
      });
      if (!id) return;
      lastOpen = performance.now();
      if (current !== starting.value || !matches(target)) {
        await command('cancel_youtube_sync', {id});
        return;
      }
      request.value = {...target, id};
      timer = setTimeout(() => {
        cancelSync();
        notify('本次自动同步已过期，可重新打开验证视频。', 'download');
      }, 600_000);
    } catch (err) { showError(err); }
    finally { if (current === starting.value) starting.value = undefined; }
  }
  function openYouTube() {
    const task = held.value ? undefined : waiting.value.find(t=>t.stage==='等待继续') ?? waiting.value[0];
    const source = held.value ? url.value.trim() : task?.source;
    if (source) void openTarget({url:source, revision:youtube.value.revision, taskId:task?.id, automatic:false});
  }

  // The site-wide hold alone says nothing about which video failed. Only a
  // fresh challenge event from that exact operation may open the browser.
  watch([verificationNeeded, youtube, () => snapshot.tasks], ([event, status]) => {
    if (!event || event.revision > status.revision) return;
    if (event.task_id && event.revision === status.revision && !snapshot.paused &&
        snapshot.tasks.some(t => t.id === event.task_id && t.status === 'running')) return;
    verificationNeeded.value = undefined;
    if (event.revision <= handledRevision) return;
    handledRevision = event.revision;
    if (!settings.auto_open_youtube || !isYouTubeLink(event.url) || snapshot.paused) return;
    if (event.task_id ? event.preview_id != null :
        event.preview_id == null || event.preview_id !== previewId.value) return;
    const target = {url:event.url, revision:event.revision, taskId:event.task_id ?? undefined, automatic:true};
    if (!matches(target) || opening.value || request.value || retryBusy.value) return;
    if (performance.now() - lastOpen < OPEN_COOLDOWN) {
      cooldown.value = true;
      return;
    }
    void openTarget(target);
  }, {flush:'post'});
  watch(youtube, () => { cooldown.value = false; });

  async function resume(r?: Request, authorized = false) {
    if (retryBusy.value || youtube.value.retrying || (r && !matches(r))) return;
    retryBusy.value = true;
    // Consume before starting any IPC. A second event cannot rearm this request.
    cancelSync();
    try {
      if (r ? !r.taskId : held.value) {
        const verified = authorized && settings.download_after_verification && !snapshot.paused;
        await analyze(false, true, r?.revision, verified ? async () => {
          if (settings.download_after_verification && !snapshot.paused) await download();
        } : undefined);
      } else await command('retry_youtube_queue', {taskId:r?.taskId, revision:r?.revision});
    } catch (err) { showError(err); }
    finally { retryBusy.value = false; }
  }
  const synced = computed(() => !!request.value && verificationReady.value === request.value.id);
  const waitingForSlot = computed(() => {
    if (!synced.value || !request.value?.taskId) return false;
    const running = snapshot.tasks.filter(t => t.kind === 'download' &&
      ['running','pausing'].includes(t.status) && (!t.downloaded || t.subtitle_pending));
    return running.length >= snapshot.settings.concurrency;
  });
  watch(() => {
    const target = request.value ?? starting.value;
    return target && !matches(target);
  }, invalid => { if (invalid) cancelSync(); });
  watch([synced, waitingForSlot], async ([ready, busy]) => {
    if (!ready) return;
    // The 10-minute limit applies to receiving authorization. Once confirmed,
    // a long download ahead of this task must not expire its queue position.
    clearTimeout(timer);
    if (busy) return;
    const current = request.value;
    // Invalidate the old preview first, then allow exactly one verified retry.
    await nextTick();
    if (current && current === request.value && synced.value && !waitingForSlot.value) await resume(current, true);
  }, {flush:'post'});
  onBeforeUnmount(cancelSync);
  return { opening, pendingSync: request, waitingForSlot, cancelSync, retryBusy, openYouTube, cooldown,
    resumeYouTube: () => resume(request.value) };
}
