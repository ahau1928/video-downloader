// Share sheets often wrap a URL in a title and punctuation. Keep signed queries intact.
function httpUrl(value: string): URL | null {
  if (!/^https?:\/\/[^\s]+$/i.test(value)) return null;
  try {
    const url = new URL(value);
    return url.hostname ? url : null;
  } catch {
    return null;
  }
}

export function isVideoLink(value: string) {
  return httpUrl(value) !== null;
}

export function isBiliLink(value: string): boolean {
  const host = httpUrl(value.trim())?.hostname.replace(/\.+$/, '');
  return !!host && (host === 'bilibili.com' || host.endsWith('.bilibili.com') ||
    host === 'b23.tv' || host.endsWith('.b23.tv'));
}

export function isBiliSeason(value: string): boolean {
  const url = httpUrl(value);
  if (!url || url.hostname !== 'space.bilibili.com' || url.username || url.password || url.port) return false;
  const [type, duplicate] = url.searchParams.getAll('type');
  if (duplicate !== undefined || (type !== undefined && type !== 'season' && type !== 'series')) return false;
  if (/^\/[1-9]\d*\/lists\/[1-9]\d*\/*$/.test(url.pathname)) return true;
  const legacy = /^\/[1-9]\d*\/channel\/(collectiondetail|seriesdetail)\/*$/.exec(url.pathname);
  if (!legacy || (type && type !== (legacy[1] === 'seriesdetail' ? 'series' : 'season'))) return false;
  const ids = url.searchParams.getAll('sid');
  return ids.length === 1 && /^[1-9]\d*$/.test(ids[0]);
}

function youtubeUrl(value: string): URL | null {
  const url = httpUrl(value);
  if (!url) return null;
  const host = url.hostname;
  return host === "youtu.be" || host === "youtube.com" || host.endsWith(".youtube.com") ? url : null;
}

export function isYouTubeLink(value: string): boolean {
  return youtubeUrl(value) !== null;
}

// Only use this key for comparison. Return the original URL to the downloader.
export function linkKey(value: string): string {
  const url = youtubeUrl(value);
  if (!url?.search || url.username || url.password || url.port) return value;
  if (url.hostname === "youtu.be") {
    if (!/^\/[\w-]+\/?$/.test(url.pathname)) return value;
  } else if (url.pathname === "/watch") {
    const ids = url.searchParams.getAll("v");
    if (ids.length !== 1 || !/^[\w-]+$/.test(ids[0])) return value;
  } else if (!/^\/shorts\/[\w-]+\/?$/.test(url.pathname)) {
    return value;
  }

  // Re-encoding URLSearchParams would also change unrelated signed fields.
  const start = value.indexOf("?");
  const hash = value.indexOf("#");
  const end = hash === -1 ? value.length : hash;
  const fields = value.slice(start + 1, end).split("&")
    .filter(field => !/^(?:pp|si|feature)(?:=|$)/.test(field));
  return value.slice(0, start) + (fields.length ? "?" + fields.join("&") : "") + value.slice(end);
}

export function parseLinks(text: string) {
  const valid: string[] = [];
  const invalid: string[] = [];
  const seen = new Set<string>();
  let duplicates = 0;
  for (const raw of text.replace(/^\uFEFF/, "").split(/\r\n?|\n/)) {
    const line = raw.trim()
      .replace(/(https?)\\:(?=\/\/space\.bilibili\.com\/)/ig, '$1:')
      // A Markdown share may include the same URL as its label and target.
      .replace(/\[(https?:\/\/space\.bilibili\.com\/[^\s\]]+)\]\(\1\)/g, '$1');
    if (!line || line === '\\') continue;
    const found = line.match(/https?:\/\/[^\s<>"“”【】「」《》，。；！？、（）]+/gi);
    for (let item of found ?? [line]) {
      if (found) {
        item = item.replace(/[.,;]+$/, "");
        if (/^https?:\/\/space\.bilibili\.com\//i.test(item)) item = item.replace(/\\+$/, '');
        if (item.endsWith(")") && !item.includes("(")) item = item.slice(0, -1);
      }
      const key = linkKey(item);
      if (seen.has(key)) { duplicates++; continue; }
      seen.add(key);
      (isVideoLink(item) ? valid : invalid).push(item);
    }
  }
  return { valid, invalid, duplicates };
}
