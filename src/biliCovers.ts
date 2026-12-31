import { biliHeld, command, proxySettings } from './store';

type Callback = (image: string) => void;
type Job = { url: string; callbacks: Set<Callback>; running: boolean; network: typeof proxySettings.value };
const jobs = new Map<string, Job>();
const recent = new Map<string, string>();
let active = 0;
let bytes = 0;

// Older tasks often have an http:// CDN address. Keep the WebView HTTPS policy
// intact and use the desktop image command with the configured route instead.
export function biliImageUrl(source: string) {
  if (!/^(?:https?:)?\/\/i\d\.hdslb\.com\/bfs\//i.test(source)) return '';
  return source.replace(/^(?:https?:)?\/\//i,'https://');
}

function remember(url: string, image: string) {
  recent.set(url,image);
  bytes += image.length;
  while (recent.size > 160 || bytes > 6 * 1024 * 1024) {
    const [key, oldest] = recent.entries().next().value!;
    recent.delete(key);
    bytes -= oldest.length;
  }
}

function pump() {
  if (biliHeld.value) return;
  for (const [key, job] of jobs) {
    if (active >= 3) return;
    if (job.running) continue;
    job.running = true;
    active++;
    void command<string | null>('bili_thumbnail', {url:job.url,network:job.network})
      .then(image => {
        if (!image?.startsWith('data:image/')) return;
        if (!recent.has(job.url)) remember(job.url,image);
        job.callbacks.forEach(show => show(image));
      })
      .catch(() => { /* A missing cover must not block downloads or show an error dialog. */ })
      .finally(() => {
        jobs.delete(key);
        active--;
        pump();
      });
  }
}

export function requestCover(url: string, show: Callback) {
  const cached = recent.get(url);
  if (cached) { show(cached); return; }
  if (biliHeld.value) return;
  const network = proxySettings.value;
  const key = JSON.stringify([url,network]);
  let job = jobs.get(key);
  if (!job) {
    job = {url,network,callbacks:new Set(),running:false};
    jobs.set(key,job);
  }
  job.callbacks.add(show);
  pump();
  return () => {
    job.callbacks.delete(show);
    if (!job.running && !job.callbacks.size) jobs.delete(key);
  };
}
