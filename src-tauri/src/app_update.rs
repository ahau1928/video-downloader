//! Application updates have their own lifecycle, independent of tool updates.
use crate::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
mod release;
#[cfg(debug_assertions)]
pub mod diagnostics;
use release::Release;

static INSTALLING: AtomicBool = AtomicBool::new(false);
pub fn installing() -> bool { INSTALLING.load(Ordering::SeqCst) }

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() }

#[derive(Clone, Serialize)]
pub struct Status {
    phase: &'static str, version: String, notes: String, date: String, kind: &'static str,
    received: u64, total: u64, checked_at: u64, error: String, busy: usize,
}

impl Default for Status {
    fn default() -> Self {
        Self { phase: "idle", version: String::new(), notes: String::new(), date: String::new(),
            kind: "full", received: 0, total: 0, checked_at: 0, error: String::new(), busy: 0 }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Cache { current: String, attempted: u64, checked: u64, light: bool, release: Option<Release> }

impl Cache {
    fn recent(&self, time: u64) -> bool {
        self.attempted != 0 && self.attempted <= time && time - self.attempted < 86400
    }
    fn status(&self) -> Status {
        let Some(release) = &self.release else { return Status::default() };
        let mut status = Status { checked_at:self.checked, ..Status::default() };
        if release.available() {
            status.phase = "available";
            status.notes = release.notes();
            status.kind = if self.light { "light" } else { "full" };
            status.total = release.size(self.light);
        } else if self.checked >= self.attempted && release.manifest.is_none() {
            status.phase = "current";
        }
        status.version = release.version.clone();
        status.date = release.date.clone();
        status
    }
}

#[derive(Default)]
struct Session { initialized: bool, cache: Cache, status: Status, generation: u64 }

impl Session {
    fn init(&mut self, app: &AppHandle) {
        if self.initialized { return; }
        self.initialized = true;
        let path = app_data_dir(app).join("app-update.json");
        if fs::metadata(&path).is_ok_and(|m|m.len() < 1024*1024) {
            if let Some(c) = fs::read(path).ok().and_then(|b|serde_json::from_slice::<Cache>(&b).ok())
                .filter(|c| c.current == env!("CARGO_PKG_VERSION")) {
                self.cache = c;
                self.status = self.cache.status();
            }
        }
    }

    fn persist(&self, app: &AppHandle) {
        let _ = atomic_json(&app_data_dir(app).join("app-update.json"), &self.cache);
    }

    fn emit(&self, app: &AppHandle) -> Status {
        let _ = app.emit("app-update", &self.status);
        self.status.clone()
    }
}

#[derive(Default)]
pub struct Controller(Mutex<Session>);

fn emit(app: &AppHandle, generation: u64, f: impl FnOnce(&mut Status)) -> bool {
    let ctl = app.state::<Controller>();
    let mut session = ctl.0.lock().unwrap();
    if session.generation != generation { return false; }
    f(&mut session.status);
    session.emit(app);
    true
}

async fn check(app: &AppHandle) -> Result<(), String> {
    let release = release::check(app).await?;
    let light = release.available() && release.can_use_light(app);
    let ctl = app.state::<Controller>();
    let mut session = ctl.0.lock().unwrap();
    session.cache.release = Some(release);
    session.cache.light = light;
    session.cache.checked = now();
    session.persist(app);
    session.status = session.cache.status();
    session.emit(app);
    Ok(())
}

// Include runnable queued jobs so a gap between two workers isn't a safe
// restart point. A site blocked pending user action remains on hold.
fn busy(app: &AppHandle) -> usize {
    let q = app.state::<queue::Queue>();
    let using_tools = q.tools.try_write().is_err() || updater::updating();
    let data = q.data.lock().unwrap();
    let running = q.running.lock().unwrap();
    let hold = youtube::youtube_status().reason.is_some();
    let pending = if data.paused { 0 } else {
        data.tasks.iter().filter(|t| t.status == "queued" && !running.contains_key(&t.id)
            && !(data.bili_guard.blocked && queue::bili::task(t))
            && !(hold && queue::youtube_task(t))).count()
    };
    (running.len() + pending).max(usize::from(using_tools))
}

fn wait_idle(app: &AppHandle, generation: u64) -> bool {
    while busy(app) != 0 {
        if app.state::<Controller>().0.lock().unwrap().generation != generation { return false; }
        thread::sleep(Duration::from_millis(400));
    }
    app.state::<Controller>().0.lock().unwrap().generation == generation
}

fn show_busy(app: &AppHandle, generation: u64, n: usize) {
    emit(app, generation, |s| {s.phase = "busy"; s.busy = n;});
}

struct Installation;
impl Drop for Installation {
    fn drop(&mut self) { INSTALLING.store(false, Ordering::SeqCst); }
}

fn finish(app: &AppHandle, generation: u64, mode: &str, update: &tauri_plugin_updater::Update, bytes: Vec<u8>) -> Result<(), String> {
    // Acquire the gate only after a verified download. A failed download must
    // never cancel a user's work or leave the dispatcher disabled.
    if INSTALLING.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return Err("正在安装软件更新。".into());
    }
    let _gate = Installation;
    let q = app.state::<queue::Queue>();
    if mode == "pause" {
        queue::task_action(app.clone(), String::new(), "pause".into())?;
        let start = Instant::now();
        while busy(app) != 0 && start.elapsed() < Duration::from_secs(90) {
            thread::sleep(Duration::from_millis(200));
        }
    }
    let active = busy(app);
    if active != 0 { show_busy(app, generation, active); return Ok(()); }
    let Ok(_tools) = q.tools.try_write() else { show_busy(app,generation,1); return Ok(()); };
    if q.closing.load(Ordering::Relaxed) { return Ok(()); }
    {
        let mut data = q.data.lock().unwrap();
        if !q.running.lock().unwrap().is_empty() { return Err("任务仍在运行，请稍后重试。".into()); }
        // A previous save may have failed. Persisting successfully below
        // supersedes the stale warning before the next launch.
        data.persistence_error.clear();
        if atomic_json(&q.store, &*data).is_err() {
            data.persistence_error = "无法保存下载队列，已停止升级。请检查磁盘空间。".into();
            return Err(data.persistence_error.clone());
        }
    }
    if !emit(app, generation, |s|s.phase = "installing") { return Ok(()); }
    browser_auth::verification::stop();
    update.install(bytes).map_err(|_| "安装程序启动失败，请重试或从 GitHub 下载完整安装包。".to_string())
}

async fn upgrade(app: &AppHandle, generation: u64, mode: &str, release: Release) -> Result<(), String> {
    if mode == "wait" && !wait_idle(app, generation) { return Ok(()); }
    let light = release.can_use_light(app);
    let update = release.prepare(app, light)?;
    if !emit(app, generation, |s| {
        s.phase = "downloading"; s.received = 0; s.total = release.size(light);
        s.kind = if light { "light" } else { "full" };
    }) { return Ok(()); }
    let mut received = 0;
    let mut last = Instant::now();
    let bytes = update.download(|chunk, total| {
        received += chunk as u64;
        if last.elapsed() >= Duration::from_millis(120) || total == Some(received) {
            last = Instant::now();
            emit(app, generation, |s| { s.received = received; if let Some(n) = total { s.total = n; } });
        }
    }, || {}).await.map_err(|_| "下载或签名验证失败，未安装更新。请检查网络后重试。")?;
    if bytes.get(..2) != Some(b"MZ") { return Err("升级包格式无效，已停止升级。".into()); }
    if mode == "wait" && busy(app) > 0 {
        emit(app, generation, |s|s.phase = "waiting");
        if !wait_idle(app, generation) { return Ok(()); }
        if !emit(app, generation, |s|s.phase = "downloading") { return Ok(()); }
    }
    finish(app, generation, mode, &update, bytes)
}

#[tauri::command]
pub fn app_update(app: AppHandle, action: String) -> Result<Status, String> {
    let ctl = app.state::<Controller>();
    let mut session = ctl.0.lock().unwrap();
    session.init(&app);
    let phase = session.status.phase;
    match action.as_str() {
        "status" => return Ok(session.status.clone()),
        "cancel" if matches!(phase, "waiting" | "busy") => {
            session.generation += 1;
            session.status = session.cache.status();
            return Ok(session.emit(&app));
        }
        "auto" | "check" if matches!(phase, "idle" | "current" | "error" | "available") => {
            if action == "auto" && (session.cache.recent(now()) ||
                !app.state::<queue::Queue>().data.lock().unwrap().settings.auto_app_update) {
                return Ok(session.status.clone());
            }
            session.cache.current = env!("CARGO_PKG_VERSION").into();
            session.cache.attempted = now();
            session.persist(&app);
            session.status = Status { phase:"checking", checked_at:session.cache.checked, ..Status::default() };
        }
        "install" if phase == "available" => {
            let n = busy(&app);
            if n > 0 {
                session.status.phase = "busy";
                session.status.busy = n;
                return Ok(session.emit(&app));
            }
            session.status.phase = "downloading";
        }
        "pause" | "wait" if phase == "busy" => {
            session.status.phase = if action == "wait" { "waiting" } else { "downloading" };
        }
        _ => return Ok(session.status.clone()),
    }
    session.generation += 1;
    let generation = session.generation;
    let release = session.cache.release.clone();
    let status = session.emit(&app);
    drop(session);
    thread::spawn(move || {
        let task = async {
            if matches!(action.as_str(), "check" | "auto") { check(&app).await }
            else if let Some(release) = release { upgrade(&app, generation, &action, release).await }
            else { Err("请重新检查软件更新。".into()) }
        };
        if let Err(error) = tauri::async_runtime::block_on(task) {
            emit(&app, generation, |s| {s.phase = "error"; s.error = error;});
        }
    });
    Ok(status)
}

#[tauri::command]
pub fn open_tool_folder(app: AppHandle, tool: String) -> Result<(), String> {
    if !matches!(tool.as_str(), "yt-dlp" | "ffmpeg" | "deno") { return Err("无效工具".into()); }
    open_path(resolve_tool(&app, &tool).to_string_lossy().into_owned())
}

#[tauri::command]
pub fn open_app_link(app: AppHandle, key: String) -> Result<(), String> {
    let target = match key.as_str() {
        "home" => release::HOME.into(),
        "help" => format!("{}/blob/main/README.md",release::HOME),
        "issues" => format!("{}/issues",release::HOME),
        "releases" => format!("{}/releases",release::HOME),
        "licenses" => {
            let path = updater::resource_path(&app, "bin/THIRD-PARTY-NOTICES.txt");
            if !path.is_file() { return Err("找不到第三方许可文件。".into()); }
            path.to_string_lossy().into_owned()
        }
        _ => return Err("无效链接".into()),
    };
    hidden_command(Path::new("explorer.exe")).arg(target).spawn()
        .map_err(|_| "无法打开目标，请检查系统默认应用。")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn daily_check_survives_restart_and_clock_change() {
        let cache = Cache { attempted:100, ..Default::default() };
        assert!(cache.recent(100) && cache.recent(86499));
        assert!(!cache.recent(99) && !cache.recent(86500));
        let legacy: queue::Settings = serde_json::from_str(r#"{"auto_update":false}"#).unwrap();
        assert!(!legacy.auto_update && legacy.auto_app_update);
    }
}
