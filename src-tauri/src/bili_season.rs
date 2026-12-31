//! Read a page of public directory entries. The queue resolves media formats
//! for each selected BV only when it has a free download slot.
use crate::{network, preview, process, queue::bili, BILI_412};
use serde::Serialize;
use serde_json::Value;
use std::{fs, path::Path, sync::{Arc, atomic::{AtomicBool, Ordering}}, thread, time::Duration};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Url};

const SEASON_API: &str = "https://api.bilibili.com/x/polymer/web-space/seasons_archives_list";
const SERIES_API: &str = "https://api.bilibili.com/x/series/archives";
const SERIES_INFO: &str = "https://api.bilibili.com/x/series/series";
const INVALID: &str = "请粘贴 B 站个人空间中的合集链接。";
const CHANGED: &str = "B 站返回的目录与当前合集不匹配，请重新读取。";
const UNAVAILABLE: &str = "暂时无法读取 B 站合集，请检查网络和代理，稍后重试。";
const LIMITED: &str = "B 站暂时限制了目录请求，请稍后重试。";

fn api_code(body: &Value) -> Option<i64> {
    body["code"].as_i64().or_else(|| body["code"].as_str()?.parse().ok())
}

// Observe both the HTTP failure and the JSON envelope before joining the
// two series requests. The sibling's cancellation must not hide a 412.
fn directory_response(output: Result<String, String>, block: impl FnOnce()) -> Result<Value, String> {
    match output {
        Ok(json) => {
            let body: Value = serde_json::from_str(&json).map_err(|_| UNAVAILABLE)?;
            if !matches!(api_code(&body), Some(-412 | 412)) { return Ok(body); }
        }
        // The process handler has already paused Bilibili for this response.
        Err(error) if error == BILI_412 => return Err(error),
        Err(error) if crate::is_bili_412(&error) => {}
        Err(_) if process::cancelled() => return Err("已停止读取合集".into()),
        Err(error) if error.contains("429") => return Err(LIMITED.into()),
        Err(_) => return Err(UNAVAILABLE.into()),
    }
    block();
    Err(BILI_412.into())
}

// Use only Bilibili's image hosts. Older queue records often store plain HTTP
// URLs. Drop any old resizing suffix before requesting a consistent small cover.
pub(crate) fn cover_url(raw: &str) -> Option<String> {
    let mut url = Url::parse(&crate::normalize_thumbnail_url(raw)).ok()?;
    let shard = url.host_str()?.strip_prefix('i')?.strip_suffix(".hdslb.com")?;
    if shard.len() != 1 || !shard.as_bytes()[0].is_ascii_digit()
        || !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty() || url.password().is_some() || url.port().is_some()
    {
        return None;
    }
    let path = url.path().split('@').next()?;
    if !path.starts_with("/bfs/") || path.len() > 512
        || !path.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-._".contains(&b))
        || !matches!(path.rsplit('.').next()?.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp")
    {
        return None;
    }
    let path = path.to_owned();
    url.set_scheme("https").ok()?;
    url.set_path(&path);
    url.set_query(None);
    url.set_fragment(None);
    Some(url.to_string())
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Kind {
    Season,
    Series,
}

#[derive(Debug, PartialEq)]
struct Season {
    kind: Kind,
    mid: u64,
    sid: u64,
}

fn positive_id(value: &str) -> Option<u64> {
    if value.starts_with('0') || !value.bytes().all(|b| b.is_ascii_digit()) { return None; }
    value.parse::<u64>().ok().filter(|&n| n > 0)
}

impl Season {
    fn parse(raw: &str) -> Option<Self> {
        let url = Url::parse(raw.trim()).ok()?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str() != Some("space.bilibili.com")
            || !url.username().is_empty() || url.password().is_some() || url.port().is_some()
        {
            return None;
        }
        let mut types = url.query_pairs().filter(|(key, _)| key == "type");
        let explicit = match types.next().as_ref().map(|(_, t)| t.as_ref()) {
            None => None,
            Some("season") => Some(Kind::Season),
            Some("series") => Some(Kind::Series),
            _ => return None,
        };
        if types.next().is_some() { return None; }
        let parts: Vec<_> = url.path().strip_prefix('/')?.trim_end_matches('/').split('/').collect();
        let (mid, sid, kind) = match parts.as_slice() {
            [mid, "lists", sid] => (positive_id(mid)?, positive_id(sid)?, explicit.unwrap_or(Kind::Season)),
            [mid, "channel", path @ ("collectiondetail" | "seriesdetail")] => {
                let kind = if *path == "seriesdetail" { Kind::Series } else { Kind::Season };
                if explicit.is_some_and(|t| t != kind) { return None; }
                let mut ids = url.query_pairs().filter(|(key, _)| key == "sid");
                let sid = positive_id(&ids.next()?.1)?;
                if ids.next().is_some() { return None; }
                (positive_id(mid)?, sid, kind)
            }
            _ => return None,
        };
        Some(Self { kind, mid, sid })
    }

    fn page_url(&self, page: u32) -> String {
        match self.kind {
            Kind::Season => format!("{SEASON_API}?mid={}&season_id={}&page_num={page}&page_size=30", self.mid, self.sid),
            Kind::Series => format!("{SERIES_API}?mid={}&series_id={}&only_normal=true&sort=desc&pn={page}&ps=30", self.mid, self.sid),
        }
    }

    fn info_url(&self, page: u32) -> Option<String> {
        // A series has a separate title endpoint. The UI keeps the first page
        // for the lifetime of the selection, so subsequent pages need only rows.
        (self.kind == Kind::Series && page == 1)
            .then(|| format!("{SERIES_INFO}?series_id={}", self.sid))
    }

    fn fetch(&self, app: &AppHandle, page: u32, network: &network::ProxySettings, flag: Arc<AtomicBool>) -> Result<SeasonPage, String> {
        if page == 0 { return Err(INVALID.into()); }
        let endpoint = self.page_url(page);
        let request = |url: &str| self.request(app, url, network, &flag);
        let Some(info_url) = self.info_url(page) else {
            return self.decode(&request(&endpoint)?, page, None);
        };
        // Fetch the title alongside the first 30 entries. Both requests stop
        // when the user cancels or replaces the preview.
        thread::scope(|scope| {
            let info = scope.spawn(|| {
                process::set_cancel(Some(flag.clone()));
                request(&info_url)
            });
            let entries = request(&endpoint);
            let header = info.join().map_err(|_| UNAVAILABLE)?;
            // A 412 on the title endpoint may have cancelled the entries.
            if header.as_ref().is_err_and(|e| e == BILI_412) { return Err(BILI_412.into()); }
            self.decode(&entries?, page, Some(&header?))
        })
    }

    fn request(&self, app: &AppHandle, endpoint: &str, network: &network::ProxySettings, flag: &AtomicBool) -> Result<Value, String> {
        bili::check(app)?;
        let proxy = network.resolve(endpoint)?.unwrap_or_default();
        let kind = match self.kind { Kind::Season => "season", Kind::Series => "series" };
        let referer = format!("https://space.bilibili.com/{}/lists/{}?type={kind}", self.mid, self.sid);
        // Fixed destination and a canonical referrer. Never forward link tracking
        // parameters, browser credentials or a URL supplied by a directory entry.
        let args = [
            "--disable", "-fsS", "--compressed", "--max-time", "15", "--connect-timeout", "6",
            "--max-filesize", "3145728", "--proxy", &proxy, "--referer", &referer,
            "--user-agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            "--", endpoint,
        ].into_iter().map(Into::into).collect();
        let output = process::run_with_input(Path::new("curl.exe"), args, Duration::from_secs(17), None, Some(app), |_| {});
        directory_response(output.map(|o| o.stdout), || {
            flag.store(true, Ordering::Relaxed);
            bili::block(app);
        })
    }

    fn data(body: &Value) -> Result<&Value, String> {
        match api_code(body) {
            Some(0) => {}
            Some(-412 | 412) => return Err(BILI_412.into()),
            Some(-352 | -799 | -509) => return Err(LIMITED.into()),
            Some(-404 | -403 | -400) => return Err("找不到这个合集或无法访问，请确认链接和公开状态。".into()),
            Some(code) => return Err(format!("B 站暂时无法提供合集目录（{code}），请稍后重试。")),
            None => return Err(UNAVAILABLE.into()),
        }
        Ok(&body["data"])
    }

    fn directory(&self, meta: &Value) -> Result<DirectoryInfo, String> {
        let key = match self.kind { Kind::Season => "season_id", Kind::Series => "series_id" };
        for (field, expected) in [("mid", self.mid), (key, self.sid)] {
            let value = &meta[field];
            if self.kind == Kind::Season && value.is_null() { continue; }
            if value.as_u64().or_else(|| value.as_str().and_then(positive_id)) != Some(expected) {
                return Err(CHANGED.into());
            }
        }
        let title = meta["name"].as_str().map(str::trim).filter(|s| !s.is_empty());
        let name = match self.kind {
            Kind::Season => title.unwrap_or("B 站合集"),
            Kind::Series => title.ok_or("未能获取 B 站系列名称，请重新读取。")?,
        };
        let name: String = name.chars().take(256).collect();
        let folder = crate::queue::season::folder_name(&name)?;
        Ok(DirectoryInfo { name, folder })
    }

    fn decode(&self, body: &Value, requested: u32, info: Option<&Value>) -> Result<SeasonPage, String> {
        let data = Self::data(body)?;
        let (num, size, directory) = match self.kind {
            Kind::Season => ("page_num", "page_size", Some(self.directory(&data["meta"])?)),
            Kind::Series => {
                let directory = if requested == 1 {
                    let header = Self::data(info.ok_or(UNAVAILABLE)?)?;
                    Some(self.directory(&header["meta"])?)
                } else { None };
                ("num", "size", directory)
            }
        };
        let number = |key: &str| data["page"][key].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or(CHANGED);
        let page = number(num)?;
        let page_size = number(size)?;
        let total = number("total")?;
        if total == 0 { return Err("这个合集还没有公开的视频。".into()); }
        if page != requested || page == 0 || !(1..=100).contains(&page_size) || page > total.div_ceil(page_size) {
            return Err(CHANGED.into());
        }
        let start = (page - 1) * page_size;
        let archives = data["archives"].as_array().ok_or(CHANGED)?;
        if archives.is_empty() || archives.len() > (total - start).min(page_size) as usize {
            return Err(CHANGED.into());
        }
        let items = archives.iter().enumerate().filter_map(|(index, item)| {
            let bvid = item["bvid"].as_str()?;
            if bvid.len() != 12 || !bvid.starts_with("BV") || !bvid.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return None;
            }
            let title = item["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).unwrap_or(bvid);
            Some(Entry {
                position: start + index as u32 + 1,
                bvid: bvid.into(),
                title: title.chars().take(512).collect(),
                cover: item["pic"].as_str().and_then(cover_url),
                duration: item["duration"].as_u64(),
            })
        }).collect();
        Ok(SeasonPage { directory, total, page, page_size, items })
    }
}

#[derive(Serialize, Debug)]
struct Entry {
    position: u32,
    bvid: String,
    title: String,
    cover: Option<String>,
    duration: Option<u64>,
}

#[derive(Serialize, Debug)]
struct DirectoryInfo {
    name: String,
    folder: String,
}

#[derive(Serialize, Debug)]
pub struct SeasonPage {
    #[serde(flatten)]
    directory: Option<DirectoryInfo>,
    total: u32,
    page: u32,
    page_size: u32,
    items: Vec<Entry>,
}

// Store small images separately from queue.json. Queue updates stay lightweight
// even when there are hundreds of completed episodes.
const CACHE_LIMIT: usize = 384;
const CACHE_IMAGE_MAX: usize = 128 * 1024;

fn data_url(bytes: &[u8]) -> Option<String> {
    let mime = crate::image_mime_from_bytes(bytes)?;
    Some(format!("data:{mime};base64,{}", crate::base64_encode(bytes)))
}

fn trim_cache(dir: &Path) {
    // Scan at most once per 32 new entries rather than once per visible tile.
    use std::sync::atomic::{AtomicUsize, Ordering};
    static WRITES: AtomicUsize = AtomicUsize::new(0);
    if WRITES.fetch_add(1, Ordering::Relaxed) % 32 != 0 { return; }
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut images: Vec<_> = entries.flatten().filter_map(|file| {
        let name = file.file_name().into_string().ok()?;
        let hash = name.strip_suffix(".img")?;
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
        if !file.file_type().ok()?.is_file() { return None; }
        Some((file.metadata().ok()?.modified().ok()?, file.path()))
    }).collect();
    if images.len() <= CACHE_LIMIT { return; }
    images.sort_unstable();
    let remove = images.len() - CACHE_LIMIT + 32;
    for (_, path) in images.into_iter().take(remove) {
        let _ = fs::remove_file(path);
    }
}

fn load_cover(dir: &Path, origin: &str, mut fetch: impl FnMut(&str) -> Result<Option<Vec<u8>>, String>) -> Option<String> {
    let path = dir.join(format!("{:x}.img", Sha256::digest(origin.as_bytes())));
    if fs::metadata(&path).is_ok_and(|m| m.len() <= CACHE_IMAGE_MAX as u64) {
        if let Some(image) = fs::read(&path).ok().and_then(|bytes| data_url(&bytes)) {
            return Some(image);
        }
    }
    let small = format!("{origin}@240w_135h_1c.webp");
    for url in [small.as_str(), origin] {
        // A missing image may use the original. A site hold must not retry.
        let Some(bytes) = fetch(url).ok()? else { continue };
        let Some(image) = data_url(&bytes) else { continue };
        if bytes.len() <= CACHE_IMAGE_MAX && fs::create_dir_all(dir).is_ok()
            && fs::write(&path, &bytes).is_ok() {
            trim_cache(dir);
        }
        return Some(image);
    }
    None
}

#[tauri::command]
pub async fn bili_thumbnail(app: AppHandle, url: String, network: network::ProxySettings) -> Option<String> {
    let origin = cover_url(&url)?;
    let dir = crate::app_data_dir(&app).join("bili-covers");
    tauri::async_runtime::spawn_blocking(move || load_cover(&dir, &origin, |url| {
        bili::check(&app)?;
        let proxy = network.resolve(&origin)?.unwrap_or_default();
        let bytes = crate::thumbnail_bytes(&app, url, "https://www.bilibili.com/", Some(&proxy), true);
        if bytes.is_none() { bili::check(&app)?; }
        Ok(bytes)
    }))
        .await.ok().flatten()
}

#[tauri::command]
pub async fn bili_season_page(app: AppHandle, url: String, page: u32, network: network::ProxySettings, id: u64) -> Result<SeasonPage, String> {
    let season = Season::parse(&url).ok_or(INVALID)?;
    bili::check(&app)?;
    let flag = preview::begin(id);
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Manager;
        let q = app.state::<crate::queue::Queue>();
        let _guard = q.tools.read().unwrap();
        process::set_cancel(Some(flag.clone()));
        let result = season.fetch(&app, page, &network, flag);
        process::set_cancel(None);
        if !result.as_ref().is_err_and(|e| e == BILI_412) { bili::check(&app)?; }
        result
    }).await.map_err(|_| "合集读取失败，请重试。".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn covers_upgrade_old_http_and_stay_on_bili_image_hosts() {
        let expected = "https://i2.hdslb.com/bfs/archive/abc123.jpg";
        for src in ["http://i2.hdslb.com/bfs/archive/abc123.jpg",
            "//i2.hdslb.com/bfs/archive/abc123.jpg@240w_135h_1c.webp",
            "https://i2.hdslb.com/bfs/archive/abc123.jpg?x=1#test"] {
            assert_eq!(cover_url(src).as_deref(), Some(expected));
        }
        for src in ["https://i0.hdslb.com.other.test/bfs/x.jpg", "http://127.0.0.1/bfs/x.jpg",
            "https://i0.hdslb.com/bfs/foo.svg", "https://i1.hdslb.com:9999/bfs/x.jpg",
            "https://user@i3.hdslb.com/bfs/x.png", "file://i0.hdslb.com/bfs/x.jpg",
            "https://i0.hdslb.com/bfs/../x.jpg", "https://i0.hdslb.com/bfs/{x,y}.jpg"] {
            assert_eq!(cover_url(src),None);
        }
    }

    #[test]
    fn local_image_cache_works_when_network_is_unavailable() {
        let url = "https://i0.hdslb.com/bfs/archive/example.jpg";
        let dir = std::env::temp_dir().join(crate::queue::unique_id());
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join(format!("{:x}.img", Sha256::digest(url.as_bytes())));
        fs::write(&file,b"RIFF....WEBPdata").unwrap();
        assert!(load_cover(&dir,url,|_| panic!("cache hit must not request a cover")).unwrap().starts_with("data:image/webp;base64,"));
        fs::write(&file,b"<html>not a thumbnail</html>").unwrap();
        assert!(load_cover(&dir,url,|_| Err(BILI_412.into())).is_none());
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn blocked_cover_does_not_fall_back_to_original() {
        let url = "https://i0.hdslb.com/bfs/archive/cover.jpg";
        let dir = std::env::temp_dir().join(crate::queue::unique_id());
        let mut calls = Vec::new();
        assert!(load_cover(&dir,url,|path| {
            calls.push(path.to_string());
            Err(BILI_412.into())
        }).is_none());
        assert_eq!(calls, [format!("{url}@240w_135h_1c.webp")]);
        calls.clear();
        assert!(load_cover(&dir,url,|path| {
            calls.push(path.to_string());
            Ok(None)
        }).is_none());
        assert_eq!(calls, [format!("{url}@240w_135h_1c.webp"),url.to_string()]);
    }

    #[test]
    fn directory_blocks_on_http_or_top_level_412_only() {
        for response in [
            Err("curl: (22) The requested URL returned error: 412".into()),
            Ok(json!({"code": -412}).to_string()),
            Ok(json!({"code": "-412"}).to_string()),
            Ok(json!({"code": 412}).to_string()),
        ] {
            let mut blocked = false;
            assert_eq!(directory_response(response, || blocked = true).unwrap_err(), BILI_412);
            assert!(blocked);
        }
        for response in [
            Err("curl: (22) The requested URL returned error: 429".into()),
            Err("curl: (28) Operation timed out after 412 milliseconds".into()),
            Ok(json!({"code": -352}).to_string()),
            Ok(json!({"code": 0,"data":{"total":412,"title":"HTTP 412","code":-412}}).to_string()),
        ] {
            let result = directory_response(response, || panic!("unexpected hold"));
            assert_ne!(result.err().as_deref(),Some(BILI_412));
        }
        assert_eq!(directory_response(Err(BILI_412.into()), || panic!("duplicate hold")).unwrap_err(), BILI_412);
    }

    #[test]
    fn season_urls_are_unambiguous_and_site_scoped() {
        let expected = Season { kind: Kind::Season, mid: 12, sid: 34 };
        for path in ["lists/34?type=season&spm=abc", "lists/34/", "channel/collectiondetail?foo=1&sid=34"] {
            assert_eq!(Season::parse(&format!("https://space.bilibili.com/12/{path}")).unwrap(), expected);
        }
        let series = Season { kind: Kind::Series, mid: 12, sid: 34 };
        for path in ["lists/34?type=series&spm=abc", "channel/seriesdetail?sid=34", "channel/seriesdetail?type=series&sid=34"] {
            assert_eq!(Season::parse(&format!("https://space.bilibili.com/12/{path}")).unwrap(), series);
        }
        for bad in ["https://space.bilibili.com/12/lists/34?type=unsupported",
            "https://space.bilibili.com/12/channel/seriesdetail?sid=34&type=season",
            "https://space.bilibili.com/12/channel/collectiondetail?sid=34&type=series",
            "https://space.bilibili.com/12/channel/seriesdetail?sid=34&sid=56",
            "https://space.bilibili.com/12/lists/34?type=series&type=series", "https://space.bilibili.com/12/lists/34?type=season&type=series",
            "https://space.bilibili.com.evil.test/12/lists/34", "https://space.bilibili.com/12/lists/0",
            "https://user@space.bilibili.com/12/lists/34", "https://space.bilibili.com/12/channel/collectiondetail?sid=34&sid=56",
            "https://www.bilibili.com/video/BV1Demo00001", "file://space.bilibili.com/12/lists/34"] {
            assert!(Season::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn directory_keeps_original_positions_and_only_bv_entries() {
        let season = Season { kind: Kind::Season, mid: 12, sid: 34 };
        let data = json!({"code":0, "data":{
            "meta":{"name":"合集·示例", "mid": "12", "season_id":34},
            "page":{"page_num":3,"page_size":30,"total":63},
            "archives":[
                {"bvid":"BV1Demo00001","title":"第一条","duration":27,"pic":"http://i0.hdslb.com/bfs/archive/a.jpg","url":"https://example.org/ignored"},
                {"bvid":"BV1/../../..","title":"不可用"},
                {"bvid":"BV1Demo00002","title":""}
            ]}});
        let result = season.decode(&data,3,None).unwrap();
        assert_eq!(result.items.len(),2);
        assert_eq!(result.items[0].duration,Some(27));
        assert_eq!(result.directory.unwrap().folder,"合集·示例");
        assert_eq!(result.items[0].cover.as_deref(),Some("https://i0.hdslb.com/bfs/archive/a.jpg"));
        assert!(result.items[1].cover.is_none());
        assert_eq!(result.items[1].position,63);
        assert_eq!(result.items[1].title,"BV1Demo00002");
        assert!(season.decode(&data,2,None).is_err());
        assert!(Season {kind:Kind::Season,mid:11,sid:34}.decode(&data,3,None).is_err());
        assert!(Season {kind:Kind::Season,mid:12,sid:35}.decode(&data,3,None).is_err());
    }

    #[test]
    fn series_uses_separate_title_only_on_first_page() {
        let series = Season::parse("https://space.bilibili.com/12/lists/34?type=series&from=share").unwrap();
        assert_eq!(series.info_url(1).unwrap(), format!("{SERIES_INFO}?series_id=34"));
        assert!(series.info_url(34).is_none());
        assert_eq!(series.page_url(34),
            format!("{SERIES_API}?mid=12&series_id=34&only_normal=true&sort=desc&pn=34&ps=30"));
        let season = Season::parse("https://space.bilibili.com/12/lists/34").unwrap();
        assert!(season.info_url(1).is_none());
        assert_eq!(season.page_url(1), format!("{SEASON_API}?mid=12&season_id=34&page_num=1&page_size=30"));
    }

    #[test]
    fn series_header_and_last_page_preserve_directory_and_positions() {
        let series = Season { kind: Kind::Series, mid: 12, sid: 34 };
        let info = json!({"code":0,"data":{"meta":{"series_id":34,"mid":"12","name":"系列:示例"}}});
        let mut page = json!({"code":0,"data":{
            "page":{"num":1,"size":30,"total":1000},
            "archives":[{"bvid":"BV1Demo00001","title":"样例","duration":31,
                         "pic":"http://i2.hdslb.com/bfs/archive/cover.jpg"}]
        }});
        let first = serde_json::to_value(series.decode(&page,1,Some(&info)).unwrap()).unwrap();
        assert_eq!(first["name"],"系列:示例");
        assert_eq!(first["folder"],"系列_示例");
        assert_eq!(first["items"][0]["cover"],"https://i2.hdslb.com/bfs/archive/cover.jpg");
        assert_eq!(first["items"][0]["position"],1);
        assert_eq!(first["total"],1000);
        assert_eq!(first["page_size"],30);
        page["data"]["page"]["num"] = json!(34);
        page["data"]["archives"] = json!(vec![json!({"bvid":"BV1Demo00002"});10]);
        let last = serde_json::to_value(series.decode(&page,34,None).unwrap()).unwrap();
        assert!(last.get("name").is_none());
        assert_eq!(last["items"][0]["position"],991);
        assert_eq!(last["items"][9]["position"],1000);
        assert!(series.decode(&page,33,None).is_err());
    }

    #[test]
    fn reject_wrong_series_or_failed_title_response() {
        let series = Season { kind: Kind::Series, mid: 12, sid: 34 };
        let page = json!({"code":0,"data":{
            "page":{"num":1,"size":30,"total":1},"archives":[{"bvid":"BV1Demo00001"}]
        }});
        for info in [
            json!({"code":0,"data":{"meta":{"mid":12,"series_id":35,"name":"A"}}}),
            json!({"code":0,"data":{"meta":{"mid":13,"series_id":34,"name":"B"}}}),
            json!({"code":0,"data":{"meta":{"mid":12,"series_id":34,"name":"  "}}}),
            json!({"code":0,"data":{"meta":{"name":"C"}}}),
        ] {
            assert!(series.decode(&page,1,Some(&info)).is_err());
        }
        assert!(series.decode(&page,1,None).is_err());
        assert_eq!(series.decode(&page,1,Some(&json!({"code":-412}))).unwrap_err(), BILI_412);
    }

    #[test]
    fn reject_empty_wrong_or_limited_pages() {
        let s = Season { kind: Kind::Season, mid: 1, sid: 2 };
        for data in [json!({"code":-352}),json!({"code":0,"data":{"page":{"total":0,"page_size":30,"page_num":1}}}),
            json!({"code":0,"data":{"page":{"total":10,"page_size":0,"page_num":1},"archives":[]}})] {
            assert!(s.decode(&data,1,None).is_err());
        }
    }
}
