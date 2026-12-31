import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue';
import { activePage, authRevision, biliHeld, grantRevision, youtube, syncYouTube, command, desktop, proxySettings, ready, settings, systemRoute, routeError } from './store';
import { isBiliLink, isVideoLink, isYouTubeLink, isBiliSeason, linkKey } from './links';
import type { Metadata } from './types';

const TTL = 120_000;
const LIMIT = 8;

export function usePreview(onFormats: (details: boolean) => void) {
  const url = ref('');
  const metadata = shallowRef<Metadata | null>(null);
  const probing = ref(false);
  const detailsLoading = ref(false);
  const probeError = ref('');
  const cached = ref(false);
  // Keep the identity of a challenged preview after its IPC call has settled.
  const previewId = ref<number>();
  const valid = computed(() => isVideoLink(url.value.trim()));
  const season = computed(() => isBiliSeason(url.value.trim()));
  const onYouTube = computed(() => isYouTubeLink(url.value.trim()));
  const held = computed(() => onYouTube.value && !!youtube.value.reason);
  const site = computed(() => {
    if (!valid.value) return '';
    if (onYouTube.value) return 'youtube';
    const host = new URL(url.value.trim()).hostname;
    if (host === 'vimeo.com' || host.endsWith('.vimeo.com')) return 'vimeo';
    if (isBiliLink(url.value)) return 'bili';
    return '';
  });
  const biliOnHold = computed(() => biliHeld.value && site.value === 'bili');
  const cache = new Map<string, { expires: number; data: Metadata }>();
  const context = computed(() => JSON.stringify([
    proxySettings.value, settings.cookies_browser,
    settings.proxy_mode === 'system' && [systemRoute.value, routeError.value],
  ]));
  let timer: ReturnType<typeof setTimeout> | undefined;
  let generation = Date.now();
  let pending = 0;

  function stop() {
    clearTimeout(timer);
    if (pending) void command('cancel_preview', { id: pending }).catch(() => {});
    generation++;
    previewId.value = undefined;
    pending = 0;
    probing.value = false;
    detailsLoading.value = false;
  }

  function reset() {
    stop();
    cached.value = false;
    metadata.value = null;
    probeError.value = '';
  }

  function remember(key: string, data: Metadata) {
    cache.delete(key);
    if (cache.size >= LIMIT) cache.delete(cache.keys().next().value!);
    cache.set(key, { expires: Date.now() + TTL, data });
  }

  async function analyze(force = false, retry = false, revision?: number, onVerified?: () => Promise<void>) {
    clearTimeout(timer);
    if (season.value || biliOnHold.value || !valid.value || !ready.value || (pending && !force)) return;
    if (held.value && (!retry || youtube.value.retrying)) return;
    const value = url.value.trim();
    const grant = site.value === 'bili' ? authRevision.value :
      site.value === 'youtube' || site.value === 'vimeo' ? grantRevision[site.value] : 0;
    const key = JSON.stringify([linkKey(value), context.value, grant]);
    reset();
    const hit = cache.get(key);
    if (!force && !retry && hit && hit.expires > Date.now()) {
      metadata.value = { ...hit.data, submitted_url: value };
      cached.value = true;
      onFormats(false);
      return;
    }
    cache.delete(key);
    const id = ++generation;
    previewId.value = id;
    pending = id;
    probing.value = true;
    try {
      const data = await command<Metadata>('probe_video', { request: {
        url: value, network: proxySettings.value, cookies_browser: settings.cookies_browser || null,
        cookies_file: null, preview_id: id, full: force, retry, retry_revision: revision,
      } });
      if (id !== generation) return;
      metadata.value = data;
      onFormats(false);
      // Reuse a successful first result even if the user queues before the cover arrives.
      remember(key, data);
      probing.value = false;
      if (onVerified) {
        // The command can finish before the status event reaches the WebView.
        if (held.value) await syncYouTube();
        if (id !== generation) return;
        if (!held.value && url.value.trim() === value) await onVerified();
        if (id !== generation) return;
      }
      detailsLoading.value = true;
      try {
        const detailed = await command<Metadata>('preview_details', { id });
        if (id !== generation) return;
        metadata.value = detailed;
        onFormats(true);
        remember(key, detailed);
      } catch { /* Missing artwork never prevents downloading. */ }
    } catch (e) {
      if (id !== generation) return;
      if (onYouTube.value) await syncYouTube().catch(() => {});
      if (id === generation && !(held.value && /验证登录或确认真人|HTTP 429/.test(String(e)))) {
        probeError.value = String(e);
      }
    } finally {
      if (id === generation) {
        pending = 0;
        probing.value = false;
        detailsLoading.value = false;
      }
    }
  }

  function schedule() {
    reset();
    if (desktop && !season.value && !held.value && !biliOnHold.value && valid.value && ready.value && activePage.value === 'download') {
      timer = setTimeout(() => void analyze(), 320);
    }
  }
  function pasteUrl(value: string) {
    if (url.value === value && (metadata.value || pending)) return;
    url.value = value;
    void analyze();
  }
  watch(url, schedule, { flush: 'sync' });
  watch(biliOnHold, onHold => { if (onHold) reset(); }, {flush:'sync'});
  watch([context, ready], () => {
    cache.clear();
    schedule();
  });
  watch(() => grantRevision.youtube, () => {
    if (site.value === 'youtube') reset();
  });
  watch(() => grantRevision.vimeo, () => {
    if (site.value === 'vimeo') reset();
  });
  watch(authRevision, () => { if (site.value === 'bili') schedule(); });
  watch(activePage, page => {
    if (page === 'download' && !metadata.value && !probeError.value && !pending) schedule();
  });
  onBeforeUnmount(() => { stop(); cache.clear(); });
  return { url, valid, season, held, biliOnHold, metadata, probing, detailsLoading, probeError, cached, analyze, pasteUrl, stop, previewId };
}
