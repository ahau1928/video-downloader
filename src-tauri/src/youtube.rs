//! A site challenge stops automatic work until a user or a paired sync requests one trial.
//! No network timer, credential storage or changes to the system proxy.
use crate::{queue, AppHandle, Emitter, Manager};
use serde::Serialize;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex};

pub const VERIFY: &str = "YouTube 要求验证登录或确认真人。请在浏览器完成验证，再用浏览器助手更新登录信息。";
pub const RATE_LIMIT: &str = "YouTube 请求过于频繁（HTTP 429），请稍后再试。";

pub fn is_link(url: &str) -> bool {
    let Ok(u) = tauri::Url::parse(url) else { return false };
    matches!(u.scheme(), "https" | "http") && u.host_str().is_some_and(|h|
        h == "youtu.be" || h == "youtube.com" || h.ends_with(".youtube.com"))
}

fn video_id(u: &tauri::Url) -> Option<String> {
    if !u.username().is_empty() || u.password().is_some() || u.port().is_some() { return None; }
    let id = if u.host_str() == Some("youtu.be") {
        u.path().strip_prefix('/')?.strip_suffix('/').unwrap_or(&u.path()[1..]).to_string()
    } else if u.path() == "/watch" {
        let mut ids = u.query_pairs().filter(|(k, _)| k == "v");
        let value = ids.next()?.1.into_owned();
        if ids.next().is_some() { return None; }
        value
    } else {
        let path = u.path().strip_prefix("/shorts/")?;
        path.strip_suffix('/').unwrap_or(path).to_string()
    };
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')).then_some(id)
}

// For comparison only. Keep all unrelated query bytes and the original URL.
pub fn link_key(value: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    if !value.contains('?') || !is_link(value) ||
        tauri::Url::parse(value).ok().as_ref().and_then(video_id).is_none() {
        return Cow::Borrowed(value);
    }
    let (base, fragment) = value.split_at(value.find('#').unwrap_or(value.len()));
    let Some((path, query)) = base.split_once('?') else { return Cow::Borrowed(value) };
    let fields: Vec<_> = query.split('&').filter(|f| {
        !matches!(f.split('=').next(), Some("pp" | "si" | "feature"))
    }).collect();
    let mut key = path.to_owned();
    if !fields.is_empty() { key.push('?'); key.push_str(&fields.join("&")); }
    key.push_str(fragment);
    Cow::Owned(key)
}

pub(crate) fn browser_url(link: &str) -> Result<String, String> {
    if !is_link(link) { return Err("请输入 YouTube 视频链接".into()); }
    let id = tauri::Url::parse(link).ok().as_ref().and_then(video_id);
    Ok(match id {
        Some(id) if id.len() == 11 => format!("https://www.youtube.com/watch?v={id}"),
        _ => "https://www.youtube.com/".into(),
    })
}

#[derive(Clone, Serialize)]
struct VerificationNeeded {
    revision: u64,
    url: String,
    preview_id: Option<u64>,
    task_id: Option<String>,
    #[serde(skip)]
    cancelled: Arc<AtomicBool>,
}

impl VerificationNeeded {
    fn active(&self, app: &AppHandle) -> bool {
        let queue = app.state::<queue::Queue>();
        let data = queue.data.lock().unwrap();
        data.settings.auto_open_youtube && !data.paused && !queue.closing.load(Ordering::Relaxed)
            && !self.cancelled.load(Ordering::Relaxed)
            && self.task_id.as_ref().is_none_or(|id| data.tasks.iter().any(|t|
                t.id == *id && t.source == self.url && t.status == "queued" && t.stage == "等待继续"))
    }
}

const WATCH: &str = "https://www.youtube.com/watch?v=";
const ENDED: &str = "此次验证已结束";

#[tauri::command]
pub fn open_youtube(app: AppHandle, url: String, revision: Option<u64>) -> Result<Option<String>, String> {
    #[cfg(debug_assertions)]
    if std::env::var_os("VIDEOTOOL_SELF_TEST").is_some() || std::env::var_os("VIDEOTOOL_TEST_DIR").is_some() {
        return Err("测试模式不打开外部网页".into());
    }
    let mut page = browser_url(&url)?;
    if let Some(revision) = revision {
        let offer = STATE.lock().unwrap().claim(revision, &url).ok_or(ENDED)?;
        if !page.starts_with(WATCH) || !offer.active(&app) { return Err(ENDED.into()); }
    }
    let mut request = None;
    if page.starts_with(WATCH) {
        let id = crate::browser_auth::verification::start_request(&page, revision)?;
        if revision.is_none() { STATE.lock().unwrap().offer = None; }
        page.push('#');
        page.push_str(&crate::browser_auth::verification::fragment(&id, revision.is_some()));
        request = Some(id);
    }
    if let Err(e) = crate::hidden_command(std::path::Path::new("explorer.exe")).arg(page).spawn() {
        if let Some(id) = request { crate::browser_auth::verification::cancel_youtube_sync(id); }
        return Err(format!("无法打开浏览器：{e}"));
    }
    Ok(request)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason { Verify, Rate }

pub fn reason(error: &str) -> Option<Reason> {
    if error == VERIFY || error.starts_with("网站要求验证登录或确认真人") {
        Some(Reason::Verify)
    } else if error == RATE_LIMIT || error.contains("HTTP 429") || error.contains("HTTP Error 429") {
        Some(Reason::Rate)
    } else {
        None
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Status {
    pub reason: Option<Reason>,
    pub retrying: bool,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permit { Other, Normal, Trial(u64) }

#[derive(Default)]
pub struct Completion {
    pub held: bool,
    first_verification: Option<u64>,
}

pub enum Origin<'a> { Preview(u64), Task(&'a str) }

impl Completion {
    // Publish only after the caller has made the waiting job visible. A status
    // change alone cannot identify which of several in-flight URLs failed.
    pub fn notify(&self, app: &AppHandle, url: &str, origin: Origin, cancelled: Arc<AtomicBool>) {
        let Some(revision) = self.first_verification else { return };
        if !browser_url(url).is_ok_and(|page| page.starts_with(WATCH)) { return; }
        let (preview_id, task_id) = match origin {
            Origin::Preview(id) => (Some(id), None),
            Origin::Task(id) => (None, Some(id.to_owned())),
        };
        let offer = VerificationNeeded { revision, url: url.to_owned(), preview_id, task_id, cancelled };
        if !offer.active(app) { return; }
        {
            let mut state = STATE.lock().unwrap();
            if !state.status.can_sync(revision) { return; }
            state.offer = Some(offer.clone());
        }
        let _ = app.emit("youtube-verification-needed", offer);
    }
}

impl Status {
    pub fn can_sync(self, expected: u64) -> bool {
        self.revision == expected && !self.retrying && self.reason == Some(Reason::Verify)
    }

    fn begin(&mut self, youtube: bool, manual: bool) -> Result<Permit, &'static str> {
        if !youtube { return Ok(Permit::Other); }
        let Some(reason) = self.reason else { return Ok(Permit::Normal) };
        if !manual || self.retrying {
            return Err(match reason { Reason::Verify => VERIFY, Reason::Rate => RATE_LIMIT });
        }
        self.retrying = true;
        self.revision += 1;
        Ok(Permit::Trial(self.revision))
    }

    // A successful operation already in flight cannot release a newer hold.
    // Keep the same hold when the trial is cancelled or fails for another reason.
    fn finish(&mut self, permit: Permit, error: Option<&str>) -> Completion {
        if permit == Permit::Other { return Completion::default(); }
        let challenge = error.and_then(reason);
        let fresh = permit == Permit::Normal && self.reason.is_none() && challenge == Some(Reason::Verify);
        if let Some(kind) = challenge {
            if self.reason != Some(kind) || self.retrying {
                self.reason = Some(kind);
                self.retrying = false;
                self.revision += 1;
            }
        } else if permit == Permit::Trial(self.revision) {
            self.retrying = false;
            if error.is_none() { self.reason = None; }
            self.revision += 1;
        }
        Completion { held: challenge.is_some(), first_verification: fresh.then_some(self.revision) }
    }
}

struct State {
    status: Status,
    offer: Option<VerificationNeeded>,
}

impl State {
    fn claim(&mut self, revision: u64, url: &str) -> Option<VerificationNeeded> {
        let offer = self.offer.as_ref()?;
        if !self.status.can_sync(revision) || offer.revision != revision || offer.url != url {
            return None;
        }
        self.offer.take()
    }
}

static STATE: Mutex<State> = Mutex::new(State {
    status: Status { reason: None, retrying: false, revision: 0 },
    offer: None,
});

#[tauri::command]
pub fn youtube_status() -> Status { STATE.lock().unwrap().status }

fn update<T>(app: &AppHandle, f: impl FnOnce(&mut Status) -> T) -> T {
    let (result, changed) = {
        let mut state = STATE.lock().unwrap();
        let before = state.status;
        let result = f(&mut state.status);
        let changed = (state.status != before).then_some(state.status);
        if changed.is_some() { state.offer = None; }
        (result, changed)
    };
    if let Some(status) = changed { let _ = app.emit("youtube-status", status); }
    result
}

pub fn begin_checked(app: &AppHandle, youtube: bool, manual: bool, expected: Option<u64>) -> Result<Permit, String> {
    update(app, |status| {
        if expected.is_some_and(|revision| !youtube || !manual || !status.can_sync(revision)) {
            return Err("此次验证已结束");
        }
        status.begin(youtube, manual)
    }).map_err(str::to_owned)
}

pub fn finish<T>(app: &AppHandle, permit: Permit, result: &Result<T, String>) -> Completion {
    let error = if crate::process::cancelled() { Some("任务已取消") }
        else { result.as_ref().err().map(String::as_str) };
    update(app, |status| status.finish(permit, error))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offer_only_on_the_first_video_challenge() {
        let mut state = Status::default();
        assert!(state.finish(Permit::Other, Some(VERIFY)).first_verification.is_none());
        let first = state.finish(Permit::Normal, Some(VERIFY));
        assert_eq!(first.first_verification, Some(state.revision));
        assert!(state.finish(Permit::Normal, Some(VERIFY)).first_verification.is_none());
        let retry = state.begin(true, true).unwrap();
        assert!(state.finish(retry, Some(VERIFY)).first_verification.is_none());
        let retry = state.begin(true, true).unwrap();
        state.finish(retry, None);
        assert!(state.finish(Permit::Normal, Some(RATE_LIMIT)).first_verification.is_none());
        assert!(state.finish(Permit::Normal, Some(VERIFY)).first_verification.is_none());
    }

    #[test]
    fn auto_open_requires_the_exact_current_video_once() {
        let url = "https://youtu.be/abc123defGH?si=test";
        let offer = VerificationNeeded {
            revision: 42, url: url.into(), preview_id: Some(7), task_id: None,
            cancelled: Arc::new(AtomicBool::new(false)),
        };
        let payload = serde_json::to_value(&offer).unwrap();
        assert_eq!(payload, serde_json::json!({
            "url":url, "revision":42, "preview_id":7, "task_id":null
        }));
        let mut state = State {
            status: Status { reason: Some(Reason::Verify), retrying: false, revision: 42 },
            offer: Some(offer),
        };
        assert!(state.claim(41, url).is_none());
        assert!(state.claim(42, "https://youtu.be/new123defGH").is_none());
        assert!(state.claim(42, url).is_some());
        assert!(state.claim(42, url).is_none());
        for raw in ["https://www.youtube.com/", "https://youtube.com/watch?v=x",
            "https://youtube.com/watch?v=abc123defGH&v=abc123defGH",
            "https://youtube.com:9999/watch?v=abc123defGH", "https://youtube.com.example/watch?v=abc123defGH"] {
            assert!(!browser_url(raw).is_ok_and(|page| page.starts_with(WATCH)));
        }
        assert_eq!(browser_url(url).unwrap(), format!("{WATCH}abc123defGH"));
        assert_eq!(browser_url("https://youtube.com/shorts/abc123defGH").unwrap(), format!("{WATCH}abc123defGH"));
    }
    #[test]
    fn sharing_tags_are_not_part_of_video_identity() {
        let link = "https://www.youtube.com/watch?v=abc123defGH&pp=foo&t=4&sig=a%2Fb+1#x";
        assert_eq!(link_key(link), "https://www.youtube.com/watch?v=abc123defGH&t=4&sig=a%2Fb+1#x");
        assert_ne!(link_key(link), link_key(&link.replace("&t=4", "&t=3")));
        assert_eq!(browser_url(link).unwrap(), "https://www.youtube.com/watch?v=abc123defGH");
        assert!(browser_url("https://youtube.com.attacker.test/").is_err());
        assert_eq!(link_key("https://youtu.be/test?si=x"), "https://youtu.be/test");
        for raw in ["https://example.org/watch?v=x&si=x", "https://youtube.com/watch?v=a&v=b&pp=c"] {
            assert_eq!(link_key(raw), raw);
        }
    }

    #[test]
    fn challenge_stops_auto_probes_but_leaves_other_sites_running() {
        let mut state = Status::default();
        assert_eq!(state.begin(true, false), Ok(Permit::Normal));
        assert!(state.finish(Permit::Normal, Some(VERIFY)).held);
        assert_eq!(state.begin(true, false), Err(VERIFY));
        assert_eq!(state.begin(false, false), Ok(Permit::Other));
        assert!(!state.finish(Permit::Other, Some("HTTP 429")).held);
        assert!(!state.finish(Permit::Normal, None).held);
        assert_eq!(state.reason, Some(Reason::Verify));
        let one = state.begin(true, true).unwrap();
        assert!(state.begin(true, true).is_err());
        assert!(state.begin(true, false).is_err());
        state.finish(one, None);
        assert_eq!(state.begin(true, false), Ok(Permit::Normal));
    }

    #[test]
    fn another_challenge_or_cancel_cannot_open_the_queue() {
        let mut state = Status::default();
        state.finish(Permit::Normal, Some("HTTP 429"));
        let first = state.begin(true, true).unwrap();
        state.finish(first, Some("任务已取消"));
        assert_eq!(state.begin(true, false), Err(RATE_LIMIT));
        let second = state.begin(true, true).unwrap();
        state.finish(Permit::Normal, Some(VERIFY));
        state.finish(second, None);
        assert_eq!(state.begin(true, false), Err(VERIFY));
        assert!(!state.retrying);
        assert!(is_link("https://m.youtube.com/watch?v=x"));
        assert!(is_link("https://youtu.be/video"));
        assert!(!is_link("https://youtube.com.example.org/watch?v=x"));
    }
}
