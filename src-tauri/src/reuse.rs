//! A preview can supply yt-dlp with its own recent info dict over stdin.
//! The queue and webview only ever receive the public ProbeResult.
use crate::{clean_proxy, ProbeResult};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque, ffi::OsString, fs, sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const TTL: Duration = Duration::from_secs(120);
const LIMIT: usize = 8;
const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(PartialEq, Eq)]
pub struct Context {
    url: String,
    route: Option<String>,
    auth: Option<[u8; 32]>,
}

pub fn context(url: &str, proxy: Option<&str>, args: &[OsString]) -> Option<Context> {
    // Browser profiles can change independently and don't expose a reliable revision.
    if args.iter().any(|a| a == "--cookies-from-browser") { return None; }
    let auth = match args.windows(2).find(|pair| pair[0] == "--cookies") {
        Some(pair) => {
            let path = &pair[1];
            if fs::metadata(path).ok()?.len() > MAX_BYTES as u64 { return None; }
            Some(Sha256::digest(fs::read(path).ok()?).into())
        }
        None => None,
    };
    Some(Context { url: crate::youtube::link_key(url).into_owned(), route: clean_proxy(proxy), auth })
}

struct Entry {
    context: Context,
    id: String,
    extractor: String,
    expires: Instant,
    formats: Vec<String>,
    bytes: Arc<[u8]>,
}

static ENTRIES: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());

pub fn prune() {
    let now = Instant::now();
    ENTRIES.lock().unwrap().retain(|e| now < e.expires);
}

fn encode(info: &Value) -> Option<Vec<u8>> {
    let mut payload = info.clone();
    // Let the app handle stale URLs exactly once with the original submitted link.
    // Otherwise yt-dlp can also trigger its own secondary webpage extraction.
    payload.as_object_mut()?.remove("webpage_url");
    let json = serde_json::to_string(&payload).ok()?;
    if json.len() > MAX_BYTES { return None; }
    if json.is_ascii() { return Some(json.into_bytes()); }
    // Embedded Python may use the Windows ANSI code page for piped stdin.
    use std::fmt::Write;
    let mut out = String::with_capacity(json.len());
    for unit in json.encode_utf16() {
        if unit < 128 { out.push(unit as u8 as char); }
        else { write!(out, "\\u{unit:04x}").ok()?; }
        if out.len() > MAX_BYTES { return None; }
    }
    Some(out.into_bytes())
}

pub fn save(context: Option<Context>, metadata: &ProbeResult, info: &Value, size: usize) {
    let Some(context) = context else { return };
    let mut entries = ENTRIES.lock().unwrap();
    entries.retain(|e| e.context != context && Instant::now() < e.expires);
    if metadata.id.is_empty() || size > MAX_BYTES || info["is_live"] == true ||
        !matches!(info["live_status"].as_str(), None | Some("not_live" | "was_live")) { return; }
    let Some(formats) = info["formats"].as_array() else { return };
    let formats: Vec<_> = formats.iter().filter_map(|f| {
        let url = f["url"].as_str()?;
        if !url.starts_with("https://") && !url.starts_with("http://") { return None; }
        Some(f["format_id"].as_str()?.to_owned())
    }).collect();
    if formats.is_empty() { return; }
    let Some(bytes) = encode(info) else { return };
    if entries.len() >= LIMIT { entries.pop_front(); }
    entries.push_back(Entry {
        context, id: metadata.id.clone(), extractor: metadata.extractor.clone(),
        expires: Instant::now() + TTL, formats, bytes: bytes.into(),
    });
}

pub fn lookup(context: Option<Context>, metadata: &ProbeResult, selector: &str) -> Option<Arc<[u8]>> {
    let context = context?;
    if !metadata.matches_source(&context.url) { return None; }
    let entries = ENTRIES.lock().unwrap();
    let entry = entries.iter().find(|e| e.context == context && e.id == metadata.id &&
        e.extractor == metadata.extractor && Instant::now() < e.expires)?;
    // Generic pages may omit codec names. Let yt-dlp evaluate the app's normal
    // fallback expression against the cached formats, just like a fresh probe.
    let automatic = selector.starts_with("bestvideo") || selector == "bestaudio/best";
    let selected = selector.split('+').all(|id| entry.formats.iter().any(|f| f == id));
    (automatic || selected).then(|| entry.bytes.clone())
}

pub fn invalidate(data: &Arc<[u8]>) {
    ENTRIES.lock().unwrap().retain(|e| !Arc::ptr_eq(&e.bytes, data));
}

pub fn needs_refresh(url: &str, error: &str) -> bool {
    if crate::is_bilibili(url) && crate::is_bili_412(error) { return false; }
    if crate::youtube::reason(error).is_some() { return false; }
    let error = error.to_ascii_lowercase();
    ["http error 400", "http error 401", "http error 403", "http error 404",
     "http error 410", "url expired", "requested format is not available",
     "no video formats", "failed to download m3u8", "unable to open url",
     "无法传入视频信息"].iter().any(|s| error.contains(s))
}
