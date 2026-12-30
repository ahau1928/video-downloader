//! Read a page of public directory entries. The queue resolves media formats
//! for each selected BV only when it has a free download slot.
use crate::{network, preview, process};
use serde::Serialize;
use serde_json::Value;
use std::{fs, path::Path, time::Duration};
use sha2::{Digest, Sha256};
use tauri::Url;

const API: &str = "https://api.bilibili.com/x/polymer/web-space/seasons_archives_list";
const INVALID: &str = "请粘贴 B 站个人空间中的合集链接。";
const CHANGED: &str = "B 站返回的目录与当前合集不匹配，请重新读取。";
const UNAVAILABLE: &str = "暂时无法读取 B 站合集，请检查网络和代理，稍后重试。";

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

#[derive(Debug, PartialEq)]
struct Season {
    mid: u64,
    sid: u64,
}

fn positive_id(value: &str) -> Option<u64> {
    if !value.bytes().all(|b| b.is_ascii_digit()) { return None; }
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
        if types.next().is_some_and(|(_, t)| t != "season") || types.next().is_some() {
            return None;
        }
        let parts: Vec<_> = url.path().strip_prefix('/')?.trim_end_matches('/').split('/').collect();
        let (mid, sid) = match parts.as_slice() {
            [mid, "lists", sid] => (positive_id(mid)?, positive_id(sid)?),
            [mid, "channel", "collectiondetail"] => {
                let mut ids = url.query_pairs().filter(|(key, _)| key == "sid");
                let sid = positive_id(&ids.next()?.1)?;
                if ids.next().is_some() { return None; }
                (positive_id(mid)?, sid)
            }
            _ => return None,
        };
        Some(Self { mid, sid })
    }

    fn fetch(&self, page: u32, network: &network::ProxySettings) -> Result<SeasonPage, String> {
        if page == 0 { return Err(INVALID.into()); }
        let proxy = network.resolve(API)?.unwrap_or_default();
        let endpoint = format!("{API}?mid={}&season_id={}&page_num={page}&page_size=30", self.mid, self.sid);
        let referer = format!("https://space.bilibili.com/{}/lists/{}?type=season", self.mid, self.sid);
        // Fixed destination and a canonical referrer. Never forward link tracking
        // parameters, browser credentials or a URL supplied by a directory entry.
        let args = [
            "--disable", "-fsS", "--compressed", "--max-time", "15", "--connect-timeout", "6",
            "--max-filesize", "3145728", "--proxy", &proxy, "--referer", &referer,
            "--user-agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            "--", &endpoint,
        ].into_iter().map(Into::into).collect();
        let output = process::run(Path::new("curl.exe"), args, Duration::from_secs(17), |_| {})
            .map_err(|error| {
                if process::cancelled() { "已停止读取合集" }
                else if error.contains("412") || error.contains("429") { "B 站暂时限制了目录请求，请稍后重试。" }
                else { UNAVAILABLE }
            })?;
        let body: Value = serde_json::from_str(&output.stdout).map_err(|_| UNAVAILABLE)?;
        self.decode(&body, page)
    }

    fn decode(&self, body: &Value, requested: u32) -> Result<SeasonPage, String> {
        match body["code"].as_i64() {
            Some(0) => {}
            Some(-352 | -412 | -799 | -509) => return Err("B 站暂时限制了目录请求，请稍后重试。".into()),
            Some(-404 | -403 | -400) => return Err("找不到这个合集或无法访问，请确认链接和公开状态。".into()),
            Some(code) => return Err(format!("B 站暂时无法提供合集目录（{code}），请稍后重试。")),
            None => return Err(UNAVAILABLE.into()),
        }
        let data = &body["data"];
        let meta = &data["meta"];
        for (field, expected) in [("mid", self.mid), ("season_id", self.sid)] {
            let value = &meta[field];
            if !value.is_null() && value.as_u64().or_else(|| value.as_str().and_then(positive_id)) != Some(expected) {
                return Err(CHANGED.into());
            }
        }
        let number = |key: &str| data["page"][key].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or(CHANGED);
        let page = number("page_num")?;
        let page_size = number("page_size")?;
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
        let name = meta["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("B 站合集");
        let name: String = name.chars().take(256).collect();
        let folder = crate::queue::season::folder_name(&name)?;
        Ok(SeasonPage { name, folder, total, page, page_size, items })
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
pub struct SeasonPage {
    name: String,
    folder: String,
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

fn load_cover(dir: &Path, origin: &str, network: &network::ProxySettings) -> Option<String> {
    let path = dir.join(format!("{:x}.img", Sha256::digest(origin.as_bytes())));
    if fs::metadata(&path).is_ok_and(|m| m.len() <= CACHE_IMAGE_MAX as u64) {
        if let Some(image) = fs::read(&path).ok().and_then(|bytes| data_url(&bytes)) {
            return Some(image);
        }
    }
    let proxy = network.resolve(origin).ok()?.unwrap_or_default();
    let small = format!("{origin}@240w_135h_1c.webp");
    for url in [small.as_str(), origin] {
        let bytes = crate::thumbnail_bytes(url, "https://www.bilibili.com/", Some(&proxy), true);
        let Some(bytes) = bytes else { continue };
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
pub async fn bili_thumbnail(app: tauri::AppHandle, url: String, network: network::ProxySettings) -> Option<String> {
    let origin = cover_url(&url)?;
    let dir = crate::app_data_dir(&app).join("bili-covers");
    tauri::async_runtime::spawn_blocking(move || load_cover(&dir, &origin, &network))
        .await.ok().flatten()
}

#[tauri::command]
pub async fn bili_season_page(url: String, page: u32, network: network::ProxySettings, id: u64) -> Result<SeasonPage, String> {
    let season = Season::parse(&url).ok_or(INVALID)?;
    let flag = preview::begin(id);
    tauri::async_runtime::spawn_blocking(move || {
        process::set_cancel(Some(flag));
        let result = season.fetch(page, &network);
        process::set_cancel(None);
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
        let settings = network::ProxySettings { proxy_mode: network::Mode::Manual, proxy: "bad".into() };
        fs::write(&file,b"RIFF....WEBPdata").unwrap();
        assert!(load_cover(&dir,url,&settings).unwrap().starts_with("data:image/webp;base64,"));
        fs::write(&file,b"<html>not a thumbnail</html>").unwrap();
        assert!(load_cover(&dir,url,&settings).is_none());
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn season_urls_are_unambiguous_and_site_scoped() {
        let expected = Season { mid: 12, sid: 34 };
        for path in ["lists/34?type=season&spm=abc", "lists/34/", "channel/collectiondetail?foo=1&sid=34"] {
            assert_eq!(Season::parse(&format!("https://space.bilibili.com/12/{path}")).unwrap(), expected);
        }
        for bad in ["https://space.bilibili.com/12/lists/34?type=series", "https://space.bilibili.com/12/lists/34?type=season&type=series",
            "https://space.bilibili.com.evil.test/12/lists/34", "https://space.bilibili.com/12/lists/0",
            "https://user@space.bilibili.com/12/lists/34", "https://space.bilibili.com/12/channel/collectiondetail?sid=34&sid=56",
            "https://www.bilibili.com/video/BV1Demo00001", "file://space.bilibili.com/12/lists/34"] {
            assert!(Season::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn directory_keeps_original_positions_and_only_bv_entries() {
        let season = Season { mid: 12, sid: 34 };
        let data = json!({"code":0, "data":{
            "meta":{"name":"合集·示例", "mid": "12", "season_id":34},
            "page":{"page_num":3,"page_size":30,"total":63},
            "archives":[
                {"bvid":"BV1Demo00001","title":"第一条","duration":27,"pic":"http://i0.hdslb.com/bfs/archive/a.jpg","url":"https://example.org/ignored"},
                {"bvid":"BV1/../../..","title":"不可用"},
                {"bvid":"BV1Demo00002","title":""}
            ]}});
        let result = season.decode(&data,3).unwrap();
        assert_eq!(result.items.len(),2);
        assert_eq!(result.items[0].duration,Some(27));
        assert_eq!(result.folder,"合集·示例");
        assert_eq!(result.items[0].cover.as_deref(),Some("https://i0.hdslb.com/bfs/archive/a.jpg"));
        assert!(result.items[1].cover.is_none());
        assert_eq!(result.items[1].position,63);
        assert_eq!(result.items[1].title,"BV1Demo00002");
        assert!(season.decode(&data,2).is_err());
        assert!(Season {mid:11,sid:34}.decode(&data,3).is_err());
        assert!(Season {mid:12,sid:35}.decode(&data,3).is_err());
    }

    #[test]
    fn reject_empty_wrong_or_limited_pages() {
        let s = Season { mid: 1, sid: 2 };
        for data in [json!({"code":-352}),json!({"code":0,"data":{"page":{"total":0,"page_size":30,"page_num":1}}}),
            json!({"code":0,"data":{"page":{"total":10,"page_size":0,"page_num":1},"archives":[]}})] {
            assert!(s.decode(&data,1).is_err());
        }
    }
}
