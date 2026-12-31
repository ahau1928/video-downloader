import { computed, reactive, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Metadata, Settings, Snapshot, Task } from "./types";
import { isBiliLink, isYouTubeLink } from './links';
import {defaultTranscode} from './transcode';
export const desktop = Boolean(
  (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__,
);
export const settings = reactive<Settings>({
  subtitles: {enabled:false,language:'bilingual',source:'prefer'},
  transcode: {...defaultTranscode},
  output_dir: "",
  proxy: "",
  proxy_mode: "system",
  cookies_browser: "",
  quality_height: null,
  output_mode: "original",
  quality_mode: "balanced",
  keep_source: true,
  concurrency: 2,
  bili_batch_size: 20,
  bili_rest_minutes: 10,
  bili_concurrency: 1,
  auto_update: true,
  auto_app_update: true,
  auto_open_youtube: true,
  download_after_verification: true,
  batch_output_dir: "",
  filename_suffix: false,
  filename_codecs: false,
});
export const snapshot = reactive<Snapshot>({
  bili_guard: {blocked:false, rest_until:0, completed:0, today:0},
  tasks: [],
  settings: { ...settings },
  paused: false,
  persistence_error: "",
});
export const activePage = ref('download');
export const messagePage = ref('download');
export const message = ref("");
let messageTimer: ReturnType<typeof setTimeout> | undefined;
export function notify(text: string, page = activePage.value) {
  clearTimeout(messageTimer);
  messagePage.value = page;
  message.value = text;
  messageTimer = setTimeout(() => { message.value = ''; }, 2600);
}
export const error = ref("");
export const toolsMessage = ref("");
export async function command<T>(
  name: string,
  args?: Record<string, unknown>,
): Promise<T> {
  if (!desktop) throw new Error("网页预览不能运行桌面命令，请使用桌面软件。");
  return invoke<T>(name, args);
}
export function showError(e: unknown) {
  error.value = String(e);
}
export const ready = ref(!desktop);
export const settingsTab = ref('general');
export function openSettings(tab: string) {
  settingsTab.value = tab;
  activePage.value = 'settings';
}

type SystemRoute = { http: string | null; https: string | null; pac: boolean };
export const systemRoute = ref<SystemRoute>();
export const routeError = ref('');
export const readingRoute = ref(false);
export const authRevision = ref(0);
export const grantRevision = reactive({ youtube: 0, vimeo: 0 });
type YouTubeStatus = { reason: 'verify' | 'rate' | null; retrying: boolean; revision: number };
export const youtube = ref<YouTubeStatus>({ reason: null, retrying: false, revision: 0 });
export const youtubeGrantChanged = ref(false);
export const verificationReady = ref('');
type VerificationNeeded = {
  revision: number;
  url: string;
  preview_id: number | null;
  task_id: string | null;
};
export const verificationNeeded = ref<VerificationNeeded>();
function updateYouTube(status: YouTubeStatus) {
  if (!status || status.revision <= youtube.value.revision) return;
  youtube.value = status;
  youtubeGrantChanged.value = false;
}
export async function syncYouTube() {
  updateYouTube(await command<YouTubeStatus>('youtube_status'));
}
export function heldByYouTube(task: Task) {
  return !!youtube.value.reason && task.kind === 'download' && task.status === 'queued' &&
    (!task.downloaded || task.subtitle_pending || task.settings.subtitles.enabled) && isYouTubeLink(task.source);
}
// The scheduler clears rest_until when the break ends. A local clock tick
// updates only the countdown, never the permission to send new requests.
export const biliHeld = computed(() => snapshot.bili_guard.blocked || snapshot.bili_guard.rest_until > 0);
export function heldByBili(task: Task) {
  return biliHeld.value && task.kind === 'download' && isBiliLink(task.source);
}
export function biliBlocked(task: Task) {
  return snapshot.bili_guard.blocked && heldByBili(task);
}
export const proxySettings = computed(() => ({
  proxy_mode: settings.proxy_mode,
  proxy: settings.proxy_mode === 'manual' ? settings.proxy.trim() : '',
}));
export const routeLabel = computed(() => {
  if (settings.proxy_mode === 'direct') return '直连';
  if (settings.proxy_mode === 'manual') return '手动代理';
  if (routeError.value) return '系统代理读取失败';
  const info = systemRoute.value;
  if (!info) return '跟随系统';
  if (info.pac) return '系统代理 · PAC';
  if (!info.https && !info.http) return '系统直连';
  return '系统代理';
});
export const routeDescription = computed(() => {
  if (settings.proxy_mode === 'manual') return settings.proxy;
  if (settings.proxy_mode === 'direct') return '不使用代理';
  const info = systemRoute.value;
  if (routeError.value) return routeError.value;
  if (!info) return desktop ? '正在读取 Windows 网络设置…' : '桌面版会读取 Windows 代理设置';
  if (info.pac) return '已设置自动代理脚本，按网址选择线路';
  if (!info.http && !info.https) return 'Windows 未设置代理，将直接连接';
  if (info.http === info.https) return info.https!;
  return `HTTPS  ${info.https || '直连'}　HTTP  ${info.http || '直连'}`;
});
export async function refreshRoute() {
  if (!desktop || readingRoute.value) return;
  readingRoute.value = true;
  try {
    systemRoute.value = await command<SystemRoute>('system_proxy_status');
    routeError.value = '';
  } catch (e) {
    routeError.value = String(e);
    systemRoute.value = undefined;
  } finally {
    readingRoute.value = false;
  }
}

type Progress = Pick<Task, 'id' | 'percent' | 'stage' | 'speed' | 'eta'>;
const byId = computed(() => new Map(snapshot.tasks.map(t => [t.id, t])));
export async function initialize() {
  if (!desktop) return () => {};
  void refreshRoute();
  const listeners = await Promise.all([
    listen<Snapshot>('queue-changed', e => Object.assign(snapshot, e.payload)),
    listen<Progress>('task-progress', ({ payload }) => {
      const task = byId.value.get(payload.id);
      if (task?.status === 'running') Object.assign(task, payload);
    }),
    listen<string>('tools-status', e => { toolsMessage.value = e.payload; }),
    listen<YouTubeStatus>('youtube-status', e => updateYouTube(e.payload)),
    listen<VerificationNeeded>('youtube-verification-needed', ({payload}) => {
      if (payload.revision >= youtube.value.revision) verificationNeeded.value = payload;
    }),
    listen<string>('youtube-sync-ready', e => { verificationReady.value = e.payload; }),
    listen<'youtube' | 'vimeo'>('browser-auth-changed', ({payload: site}) => {
      if (site !== 'youtube' && site !== 'vimeo') return;
      grantRevision[site]++;
      if (site === 'youtube' && youtube.value.reason) youtubeGrantChanged.value = true;
    }),
    listen<string>('browser-auth-error', e => showError(e.payload)),
  ]);
  const cleanup = () => listeners.forEach(stop => stop());
  try {
    void syncYouTube().catch(showError);
    const state = await command<Snapshot>('queue_snapshot');
    Object.assign(snapshot, state);
    Object.assign(settings, state.settings);
    ready.value = true;
    return cleanup;
  } catch (e) {
    cleanup();
    throw e;
  }
}
export function frozenSettings() {
  return JSON.parse(JSON.stringify(settings)) as Settings;
}
export async function saveSettings() {
  const origin = activePage.value;
  await command("save_settings", { settings: frozenSettings() });
  notify("设置已保存", origin);
}
export async function action(id: string, action: string) {
  try {
    await command("task_action", { id, action });
  } catch (e) {
    showError(e);
  }
}
export async function chooseDirectory(batch = false) {
  const path = await command<string | null>("select_download_dir");
  if (path) {
    if (batch) settings.batch_output_dir = path;
    else settings.output_dir = path;
    await saveSettings();
  }
}
export async function addTasks(
  sources: string[],
  kind: string,
  start: boolean,
  metadata: Metadata | null = null,
  video: string | null = null,
  audio: string | null = null,
  overrides: Partial<Settings> = {},
) {
  const count = await command<number>("add_tasks", {
    request: {
      sources,
      kind,
      start,
      metadata,
      video_format_id: video,
      audio_format_id: audio,
      settings: { ...frozenSettings(), ...overrides },
    },
  });
  const skipped = sources.length - count;
  const status = start ? (snapshot.paused ? '已加入暂停的队列' : '已加入队列') : '已加入等待队列';
  notify(count ? `${count} 项${status}${skipped ? '，已跳过 ' + skipped + ' 项重复任务' : ''}` : '相同任务已在队列中', kind);
  return count;
}
export function label(t: Task) {
  if (t.status === 'queued' && heldByBili(t)) return snapshot.bili_guard.blocked ? 'B 站已暂停' : 'B 站休息中';
  if (heldByYouTube(t)) return youtube.value.reason === 'rate' ? '等待重试' : '等待验证';
  return ({
    awaiting_name: "等待选择文件名",
    paused: t.stage,
    pausing: "正在暂停",
    queued: "排队中",
    waiting: "等待开始",
    interrupted: "待恢复",
    running: t.stage,
    done: t.output?.skipped ? "已跳过重复" : "已完成",
    error: t.stage,
    cancelled: "已取消",
  } as Record<string, string>)[t.status] || t.stage;
}
export async function openFolder(path: string) {
  try {
    await command("open_path", { path });
  } catch (e) {
    showError(e);
  }
}
