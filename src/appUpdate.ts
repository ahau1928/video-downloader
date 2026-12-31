import { computed, ref, shallowRef } from 'vue';
import { listen } from '@tauri-apps/api/event';
import { command, desktop, settings, showError } from './store';

type Action = 'status' | 'check' | 'auto' | 'install' | 'pause' | 'wait' | 'cancel';
type AppLink = 'home' | 'help' | 'issues' | 'releases' | 'licenses';
interface AppUpdate {
  phase: 'idle' | 'checking' | 'current' | 'available' | 'busy' | 'waiting' | 'downloading' | 'installing' | 'error';
  version: string;
  notes: string;
  date: string;
  kind: 'full' | 'light';
  received: number;
  total: number;
  checked_at: number;
  error: string;
  busy: number;
}

// Keep this state alive across tab changes. Rust owns the download and queue.
export const appUpdate = shallowRef<AppUpdate>({
  phase: 'idle', version: '', notes: '', date: '', kind: 'full',
  received: 0, total: 0, checked_at: 0, error: '', busy: 0,
});
const pending = ref<Action>();
export const appCommandPending = computed(() => !!pending.value);
export const canCheck = computed(() => ['idle', 'current', 'available', 'error'].includes(appUpdate.value.phase));
export const checkingApp = computed(() => appUpdate.value.phase === 'checking' ||
  pending.value === 'check' || pending.value === 'auto');
export const updateProgress = computed(() => {
  const { total, received } = appUpdate.value;
  if (!(total > 0)) return undefined;
  return Math.min(100, Math.max(0, Math.floor(received / total * 100)));
});
export const appBadge = computed(() => {
  switch (appUpdate.value.phase) {
    case 'available':
    case 'busy': return '发现新版本';
    case 'waiting': return '等待升级';
    case 'downloading': return updateProgress.value == null ? '下载中' : '下载 ' + updateProgress.value + '%';
    case 'installing': return '安装中';
    default: return '';
  }
});

let manualCheck = false;
export async function updateApp(action: Action) {
  if (!desktop || pending.value) return;
  if ((action === 'auto' || action === 'check') && !canCheck.value) return;
  if (action === 'auto' && (!settings.auto_app_update || manualCheck)) return;
  if (action === 'check') manualCheck = true;
  pending.value = action;
  const previous = appUpdate.value;
  try {
    const result = await command<AppUpdate>('app_update', { action });
    // A progress event may have overtaken the command reply.
    if (previous === appUpdate.value) appUpdate.value = result;
  } catch (e) {
    if (previous === appUpdate.value || appUpdate.value.phase === 'checking') {
      appUpdate.value = { ...appUpdate.value, phase: 'error', error: String(e) };
    }
  } finally {
    pending.value = undefined;
  }
}

export async function startAppUpdates() {
  const stop = await listen<AppUpdate>('app-update', ({ payload }) => { appUpdate.value = payload; });
  // Only restore the cached result on startup. The backend enforces a daily limit.
  void updateApp('status');
  const timer = setTimeout(() => { void updateApp('auto'); }, 20_000);
  return () => { clearTimeout(timer); stop(); };
}

export function openAppLink(key: AppLink) {
  return command('open_app_link', { key }).catch(showError);
}
