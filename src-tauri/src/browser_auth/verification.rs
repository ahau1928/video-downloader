//! One confirmation opened from the desktop. Native Messaging runs in another
//! process, so an expiring request pairs that browser window with this process.
//! Only the live desktop can promote an encrypted response to the saved grant.
use super::*;
use std::time::{Duration, Instant, SystemTime};

const LIFETIME: Duration = Duration::from_secs(600);
const INVALID: &str = "本次验证已结束或视频不匹配，请从下载器重新打开。";

#[derive(Serialize, Deserialize)]
struct Request {
    id: String,
    video: String,
    expires: u64,
    #[serde(default)]
    automatic: bool,
}

// Older helpers understand only the manual marker. Bind the kind to the
// request, so rewriting the fragment cannot turn an automatic visit into one.
pub(crate) fn fragment(id: &str, automatic: bool) -> String {
    let name = if automatic { "vd-verify-auto" } else { "vd-verify" };
    format!("{name}={id}")
}

impl Request {
    fn accepts(&self, url: &str, at: u64) -> bool {
        if at >= self.expires || self.id.len() != 32 || !self.id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }
        let Ok(page) = tauri::Url::parse(url) else { return false };
        page.host_str() == Some("www.youtube.com") && page.path() == "/watch"
            && site(url) == Some("youtube")
            && page.fragment() == Some(fragment(&self.id, self.automatic).as_str())
            && youtube::browser_url(url).is_ok_and(|url| url == self.video)
    }
}

struct Pending {
    id: String,
    revision: u64,
    deadline: Instant,
    grant: Option<SystemTime>,
    dir: PathBuf,
}

static CURRENT: Mutex<Option<Pending>> = Mutex::new(None);

fn path(dir: &Path, id: &str, ext: &str) -> PathBuf {
    dir.join(format!("verify-{id}.{ext}"))
}
fn grant_time(dir: &Path) -> Option<SystemTime> {
    fs::metadata(dir.join("youtube.bin")).and_then(|m| m.modified()).ok()
}
impl Drop for Pending {
    fn drop(&mut self) {
        for ext in ["json", "claimed", "response"] {
            let _ = fs::remove_file(path(&self.dir, &self.id, ext));
        }
    }
}

fn issue(dir: PathBuf, video: String, revision: u64, automatic: bool) -> Result<Pending, String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| "无法创建验证请求")?;
    let id = format!("{:032x}", u128::from_le_bytes(bytes));
    let request = Request { id: id.clone(), video, expires: now() + LIFETIME.as_secs(), automatic };
    atomic_json(&path(&dir, &id, "json"), &request)?;
    Ok(Pending { id, revision, deadline: Instant::now() + LIFETIME, grant: grant_time(&dir), dir })
}

pub fn start_request(video: &str, expected: Option<u64>) -> Result<String, String> {
    let mut pending = CURRENT.lock().unwrap();
    let status = youtube::youtube_status();
    if !status.can_sync(expected.unwrap_or(status.revision)) { return Err(INVALID.into()); }
    let request = issue(root(), video.to_owned(), status.revision, expected.is_some())?;
    let id = request.id.clone();
    *pending = Some(request);
    Ok(id)
}

#[tauri::command]
pub fn cancel_youtube_sync(id: String) {
    let mut pending = CURRENT.lock().unwrap();
    if pending.as_ref().is_some_and(|p| p.id == id) { *pending = None; }
}

pub fn stop() { *CURRENT.lock().unwrap() = None; }

fn check(dir: &Path, url: &str, claim: bool) -> Result<String, String> {
    let parsed = tauri::Url::parse(url).map_err(|_| INVALID)?;
    let id = parsed.fragment().and_then(|f| f.strip_prefix("vd-verify=")
        .or_else(|| f.strip_prefix("vd-verify-auto="))).ok_or(INVALID)?;
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(INVALID.into()); }
    let ticket = path(dir, id, "json");
    let request: Request = serde_json::from_slice(&fs::read(&ticket).map_err(|_| INVALID)?)
        .map_err(|_| INVALID)?;
    if request.id != id || !request.accepts(url, now()) { return Err(INVALID.into()); }
    if claim {
        // Two tabs cannot both claim one authorization.
        fs::rename(ticket, path(dir, id, "claimed")).map_err(|_| INVALID)?;
    }
    Ok(id.to_owned())
}

pub(super) fn handle(m: Message) -> Result<Value, String> {
    let dir = root();
    let save_grant = m.action == "verified";
    let id = check(&dir, &m.url, save_grant)?;
    if !save_grant { return Ok(serde_json::json!({"ok":true})); }
    let response = path(&dir, &id, "response");
    save_to("youtube", m.cookies, "浏览器助手 · 验证后同步", &response)?;
    if !path(&dir, &id, "claimed").is_file() && response.exists() {
        let _ = fs::remove_file(response);
        return Err(INVALID.into());
    }
    Ok(serde_json::json!({"ok":true,"message":"授权已交给本机下载器，可以返回下载器查看进度。"}))
}

fn collect(pending: &mut Option<Pending>, status: youtube::Status) -> Option<String> {
    let current = pending.as_ref()?;
    if !status.can_sync(current.revision) || Instant::now() >= current.deadline ||
        grant_time(&current.dir) != current.grant {
        *pending = None;
        return None;
    }
    let response = path(&current.dir, &current.id, "response");
    if !response.is_file() { return None; }
    fs::rename(response, current.dir.join("youtube.bin")).ok()?;
    let id = current.id.clone();
    *pending = None;
    Some(id)
}

pub fn poll() -> Option<String> {
    let mut pending = CURRENT.lock().unwrap();
    if pending.is_none() { return None; }
    collect(&mut pending, youtube::youtube_status())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hold() -> youtube::Status {
        youtube::Status { revision: 8, retrying: false, reason: Some(youtube::Reason::Verify) }
    }
    const VIDEO: &str = "https://www.youtube.com/watch?v=abcdefghijk";

    #[test]
    fn match_only_the_requested_video_and_consume_once() {
        let dir = std::env::temp_dir().join(queue::unique_id());
        let request = issue(dir.clone(), VIDEO.into(), 8, false).unwrap();
        let url = format!("{VIDEO}#vd-verify={}", request.id);
        for wrong in [url.replace("abcdefghijk", "abcdefghijx"), url.replace("www.", "evil."),
            url.replace("https:", "http:"), url.replace("vd-verify=", "vd-verify=../")] {
            assert!(check(&dir, &wrong, true).is_err());
        }
        let id = check(&dir, &url, false).unwrap();
        assert_eq!(check(&dir, &url, true).unwrap(), id);
        assert!(check(&dir, &url, true).is_err());
        let mut pending = Some(request);
        fs::write(path(&dir, &id, "response"), b"synthetic").unwrap();
        assert_eq!(collect(&mut pending, hold()), Some(id));
        assert_eq!(collect(&mut pending, hold()), None);
        fs::remove_file(dir.join("youtube.bin")).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn automatic_and_manual_requests_are_not_interchangeable() {
        let dir = std::env::temp_dir().join(queue::unique_id());
        for automatic in [false, true] {
            let request = issue(dir.clone(), VIDEO.into(), 8, automatic).unwrap();
            let manual = format!("{VIDEO}#vd-verify={}", request.id);
            let auto = format!("{VIDEO}#vd-verify-auto={}", request.id);
            let (right, wrong) = if automatic { (auto, manual) } else { (manual, auto) };
            assert!(check(&dir, &wrong, true).is_err());
            assert_eq!(check(&dir, &right, true).unwrap(), request.id);
            assert!(check(&dir, &right, true).is_err());
        }
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn stale_or_revoked_requests_never_replace_the_saved_grant() {
        let dir = std::env::temp_dir().join(queue::unique_id());
        for mode in ["revoked", "expired", "limit", "replaced", "retrying", "closed"] {
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("youtube.bin"), b"original").unwrap();
            let mut current = issue(dir.clone(), VIDEO.into(), 8, false).unwrap();
            let mut status = hold();
            match mode {
                "revoked" => fs::remove_file(dir.join("youtube.bin")).unwrap(),
                "expired" => current.deadline = Instant::now(),
                "limit" => status.reason = Some(youtube::Reason::Rate),
                "replaced" => status.revision += 1,
                "retrying" => status.retrying = true,
                _ => status.reason = None,
            }
            fs::write(path(&dir, &current.id, "response"), b"new").unwrap();
            assert_eq!(collect(&mut Some(current), status), None);
            if mode != "revoked" {
                assert_eq!(fs::read(dir.join("youtube.bin")).unwrap(), b"original");
                fs::remove_file(dir.join("youtube.bin")).unwrap();
            }
            fs::remove_dir(&dir).unwrap();
        }
    }
}
