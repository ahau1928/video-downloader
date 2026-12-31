//! Site-local scheduling. The 412 latch and the timed break are independent:
//! only an explicit user action can clear the latch, even after a restart.
use super::{publish, Queue, Settings, Snapshot, Task};
use crate::is_bilibili;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{atomic::{AtomicBool, Ordering}, Arc},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

const HOLD: &str = "B 站请求已暂停，请确认网站恢复后手动继续。";
const BREAK: &str = "B 站正在按设置休息，请在休息结束后再试。";

pub(super) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

pub(super) fn local_day() -> u32 {
    let mut time = windows_sys::Win32::Foundation::SYSTEMTIME::default();
    // SAFETY: GetLocalTime only writes to the supplied SYSTEMTIME.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut time); }
    time.wYear as u32 * 10_000 + time.wMonth as u32 * 100 + time.wDay as u32
}

pub(super) fn clamp(settings: &mut Settings) {
    settings.bili_batch_size = settings.bili_batch_size.clamp(1, 1000);
    settings.bili_rest_minutes = settings.bili_rest_minutes.clamp(1, 1440);
    settings.bili_concurrency = settings.bili_concurrency.clamp(1, 4);
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Guard {
    pub blocked: bool,
    pub rest_until: u64,
    rest_started: u64,
    pub completed: usize,
    pub today: usize,
    day: u32,
}

impl Guard {
    pub(super) fn refresh(&mut self, now: u64, day: u32) -> bool {
        let mut changed = false;
        if self.day != day {
            self.day = day;
            self.today = 0;
            changed = true;
        }
        if self.rest_until != 0 && self.rest_until <= now {
            self.rest_started = 0;
            self.rest_until = 0;
            self.completed = 0;
            changed = true;
        }
        changed
    }

    // Reserve a place for every active job, including its follow-up subtitles.
    // Two concurrent workers must not both take the last spot in a batch.
    pub(super) fn can_start(&self, settings: &Settings, active: usize) -> bool {
        !self.blocked && self.rest_until == 0
            && active < settings.bili_concurrency.clamp(1, 4)
            && active < settings.bili_batch_size.clamp(1, 1000).saturating_sub(self.completed)
    }

    fn schedule(&mut self, settings: &Settings, now: u64, active: usize) {
        let seconds = settings.bili_rest_minutes.clamp(1, 1440) * 60;
        if self.rest_until != 0 {
            // Editing the duration keeps time already spent resting.
            self.rest_until = self.rest_started.saturating_add(seconds);
        } else if active == 0 && self.completed >= settings.bili_batch_size.clamp(1, 1000) {
            self.rest_started = now;
            self.rest_until = now.saturating_add(seconds);
        }
    }

    fn complete(&mut self, settings: &Settings, now: u64, day: u32, active: usize, saved: bool) {
        self.refresh(now, day);
        if saved {
            self.today = self.today.saturating_add(1);
            self.completed = self.completed.saturating_add(1);
        }
        self.schedule(settings, now, active);
    }
}

pub(crate) fn task(t: &Task) -> bool {
    t.kind == "download" && is_bilibili(&t.source)
}

type Running = HashMap<String, Arc<AtomicBool>>;

pub(super) fn active(data: &Snapshot, running: &Running) -> usize {
    if running.is_empty() { return 0; }
    data.tasks.iter().filter(|t| running.contains_key(&t.id) && task(t)).count()
}

pub(super) fn settings_changed(data: &mut Snapshot, active: usize) {
    let now = now();
    let day = local_day();
    data.bili_guard.refresh(now, day);
    data.bili_guard.schedule(&data.settings, now, active);
    data.bili_guard.refresh(now, day);
}

pub(super) fn finished(data: &mut Snapshot, active: usize, saved: bool) {
    data.bili_guard.complete(&data.settings, now(), local_day(), active, saved);
}

pub(crate) fn blocked(app: &AppHandle) -> bool {
    app.state::<Queue>().data.lock().unwrap().bili_guard.blocked
}

pub(crate) fn check(app: &AppHandle) -> Result<(), String> {
    let q = app.state::<Queue>();
    let data = q.data.lock().unwrap();
    if data.bili_guard.blocked { return Err(HOLD.into()); }
    if data.bili_guard.rest_until > now() { return Err(BREAK.into()); }
    Ok(())
}

fn pause_site(data: &mut Snapshot, running: &Running) -> bool {
    if data.bili_guard.blocked { return false; }
    data.bili_guard.blocked = true;
    for t in &mut data.tasks {
        let Some(flag) = running.get(&t.id) else { continue };
        // A pre-existing cancel or global pause must keep its own semantics.
        if !task(t) || flag.swap(true, Ordering::Relaxed) { continue; }
        t.status = "pausing".into();
        t.stage = "B 站返回 412，正在暂停".into();
        t.speed.clear();
        t.eta.clear();
    }
    true
}

pub(crate) fn block(app: &AppHandle) {
    let q = app.state::<Queue>();
    let mut data = q.data.lock().unwrap();
    let changed = pause_site(&mut data, &q.running.lock().unwrap());
    if changed { publish(app, &q, &mut data, true); }
}

#[tauri::command]
pub fn resume_bili(app: AppHandle) -> Result<(), String> {
    let q = app.state::<Queue>();
    let mut data = q.data.lock().unwrap();
    if !data.bili_guard.blocked { return Ok(()); }
    if active(&data, &q.running.lock().unwrap()) > 0 {
        return Err("B 站任务正在停止，请稍后再恢复。".into());
    }
    data.bili_guard.blocked = false;
    data.bili_guard.refresh(now(), local_day());
    // A manual site resume must neither unpause the whole queue nor start
    // entries deliberately left in the waiting list.
    publish(&app, &q, &mut data, true);
    if data.persistence_error.is_empty() { Ok(()) } else { Err(data.persistence_error.clone()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::{restore, AddRequest};

    #[test]
    fn original_queues_get_bili_defaults_and_dedup_ignores_throttles() {
        let old: Snapshot = serde_json::from_str(r#"{"tasks":[],"settings":{"concurrency":2},"paused":false}"#).unwrap();
        let mut settings = old.settings.clone();
        assert_eq!(settings.bili_batch_size, 20);
        assert_eq!(settings.bili_rest_minutes, 10);
        assert_eq!(settings.bili_concurrency, 1);
        assert_eq!(old.bili_guard, Guard::default());
        settings.bili_batch_size = 0;
        settings.bili_rest_minutes = 99999;
        settings.bili_concurrency = 7;
        clamp(&mut settings);
        assert_eq!((settings.bili_batch_size,settings.bili_rest_minutes,settings.bili_concurrency),(1,1440,4));
        assert_eq!(old.settings.task_key(), settings.task_key());
    }

    #[test]
    fn batch_reserves_capacity_counts_only_saved_media_and_resumes_at_deadline() {
        let settings = Settings {bili_concurrency:3,bili_batch_size:2,bili_rest_minutes:2,..Default::default()};
        let mut guard = Guard::default();
        assert!(guard.can_start(&settings,1));
        assert!(!guard.can_start(&settings,2));
        guard.complete(&settings,100,1,1,false);
        assert_eq!((guard.completed,guard.today), (0,0));
        guard.complete(&settings,101,1,1,true);
        assert!(!guard.can_start(&settings,1));
        assert_eq!(guard.rest_until,0);
        guard.complete(&settings,102,1,0,true);
        assert_eq!(guard.rest_until,222);
        assert!(!guard.can_start(&settings,0));
        assert!(!guard.refresh(221,1));
        let mut persisted: Guard = serde_json::from_value(serde_json::to_value(guard).unwrap()).unwrap();
        assert!(persisted.refresh(222,1));
        assert!(persisted.can_start(&settings,0));
        assert_eq!((persisted.completed,persisted.today),(0,2));
        persisted.complete(&settings,223,2,0,true);
        assert_eq!((persisted.completed,persisted.today),(1,1));
    }

    #[test]
    fn changes_keep_elapsed_rest_and_do_not_stop_in_flight_jobs() {
        let mut settings = Settings {bili_batch_size:2,bili_rest_minutes:5,..Default::default()};
        let mut guard = Guard::default();
        guard.complete(&settings,100,1,0,true);
        settings.bili_batch_size = 1;
        guard.schedule(&settings,110,1);
        assert_eq!(guard.rest_until,0);
        assert!(!guard.can_start(&settings,0));
        guard.complete(&settings,118,1,0,false);
        assert_eq!(guard.rest_until,418);
        settings.bili_rest_minutes = 2;
        guard.schedule(&settings,150,0);
        assert_eq!(guard.rest_until,238);
        guard.blocked = true;
        assert!(guard.refresh(238,2));
        assert_eq!(guard.rest_until,0);
        assert!(guard.blocked);
        assert!(!guard.can_start(&settings,0));
    }

    #[test]
    fn denial_cancels_only_active_bili_jobs_and_survives_restart() {
        let mut state = Snapshot::default();
        let req: AddRequest = serde_json::from_value(serde_json::json!({
            "sources":["https://www.bilibili.com/video/BV1Demo00001","https://b23.tv/demo",
                 "https://vimeo.com/1","https://www.youtube.com/watch?v=abcdefg",
                 "https://bilibili.com/video/BV1Demo00002","https://b23.tv/keep",
                 "https://m.bilibili.com/video/BV1Demo00003"],
            "kind":"download","settings":{},"start":true
        })).unwrap();
        req.append_to(&mut state);
        let mut running = Running::new();
        for t in state.tasks.iter_mut().take(6) {
            running.insert(t.id.clone(),Arc::new(AtomicBool::new(false)));
            t.status="running".into();
        }
        state.tasks[4].kind = "transcode".into();
        running[&state.tasks[5].id].store(true,Ordering::Relaxed);
        state.tasks[5].stage="正在取消".into();
        assert!(pause_site(&mut state,&running));
        assert!(!pause_site(&mut state,&running));
        assert!(!state.paused);
        assert_eq!(state.tasks[5].stage,"正在取消");
        assert_eq!(state.tasks[6].status,"queued");
        for (i,t) in state.tasks.iter().take(5).enumerate() {
            assert_eq!(running[&t.id].load(Ordering::Relaxed),i<2);
            assert_eq!(t.status=="pausing",i<2);
        }
        let mut restored:Snapshot = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        restore(&mut restored);
        assert!(restored.bili_guard.blocked);
        assert!(!restored.bili_guard.can_start(&restored.settings,0));
        assert!(!restored.paused);
    }
}
