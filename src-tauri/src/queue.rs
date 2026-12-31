use crate::*;
pub(crate) mod season;
pub(crate) mod bili;
pub use season::{Season, SeasonBatch};
use std::{collections::HashMap, sync::atomic::{AtomicBool, Ordering}, time::Duration};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {pub subtitles:crate::subtitles::Options,pub transcode:crate::transcode::Options,pub output_dir:String,#[serde(flatten)] pub network:network::ProxySettings,pub cookies_browser:String,pub quality_height:Option<u64>,pub output_mode:String,pub quality_mode:String,pub keep_source:bool,pub concurrency:usize,pub bili_batch_size:usize,pub bili_rest_minutes:u64,pub bili_concurrency:usize,pub auto_update:bool,pub auto_app_update:bool,pub auto_open_youtube:bool,pub download_after_verification:bool,pub batch_output_dir:String,pub filename_suffix:bool,pub filename_codecs:bool}
impl Default for Settings {fn default()->Self{Self{subtitles:crate::subtitles::Options::default(),transcode:crate::transcode::Options::default(),output_dir:get_default_download_dir(),network:Default::default(),cookies_browser:String::new(),quality_height:None,output_mode:"original".into(),quality_mode:"balanced".into(),keep_source:true,concurrency:2,bili_batch_size:20,bili_rest_minutes:10,bili_concurrency:1,auto_update:true,auto_app_update:true,auto_open_youtube:true,download_after_verification:true,batch_output_dir:String::new(),filename_suffix:false,filename_codecs:false}}}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {#[serde(default, skip_serializing_if="Option::is_none")] pub season:Option<Season>,#[serde(default)] pub subtitle_pending:bool,pub id:String,pub kind:String,pub source:String,pub title:String,pub status:String,pub stage:String,pub percent:f64,pub speed:String,pub eta:String,pub error:String,pub created:u64,pub settings:Settings,pub metadata:Option<ProbeResult>,pub video_format_id:Option<String>,pub audio_format_id:Option<String>,pub output:Option<DownloadResult>,pub downloaded:Option<DownloadResult>,#[serde(default)] pub name_conflict:Option<engine::NameConflict>,#[serde(default)] pub conflict_action:String}
#[derive(Clone, Serialize, Deserialize)]
pub struct Snapshot {#[serde(default)] pub bili_guard:bili::Guard,pub tasks:Vec<Task>,pub settings:Settings,pub paused:bool,#[serde(default)] pub persistence_error:String}
impl Default for Snapshot {fn default()->Self{Self{bili_guard:Default::default(),tasks:vec![],settings:Settings::default(),paused:false,persistence_error:String::new()}}}
pub struct Queue {pub data:Mutex<Snapshot>,pub running:Mutex<HashMap<String,Arc<AtomicBool>>>,pub transcode:Mutex<()>,pub tools:std::sync::RwLock<()>,pub store:PathBuf,pub closing:AtomicBool}
thread_local! {static TASK:std::cell::RefCell<Option<String>>=const{std::cell::RefCell::new(None)};}
pub fn current()->Option<String>{TASK.with(|v|v.borrow().clone())}
pub fn unique_id()->String{format!("{}-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos(),std::process::id())}
fn save(q:&Queue,d:&mut Snapshot){if let Err(e)=crate::atomic_json(&q.store,d){d.persistence_error=format!("任务保存失败：{e}")}else{d.persistence_error.clear()}}
struct Dispatcher(thread::Thread);

fn publish(app: &AppHandle, q: &Queue, d: &mut Snapshot, persist: bool) {
    if persist { save(q, d); }
    let _ = app.emit("queue-changed", &*d);
    if !d.paused && d.tasks.iter().any(|t| t.status == "queued") {
        if let Some(worker) = app.try_state::<Dispatcher>() { worker.0.unpark(); }
    }
}
pub fn edit(app:&AppHandle,id:&str,f:impl FnOnce(&mut Task),persist:bool){let q=app.state::<Queue>();let mut d=q.data.lock().unwrap();if let Some(t)=d.tasks.iter_mut().find(|t|t.id==id){f(t)}publish(app,&q,&mut d,persist)}
#[derive(Serialize, Clone)]
struct Progress<'a> {
    id: &'a str,
    percent: f64,
    stage: &'a str,
    speed: &'a str,
    eta: &'a str,
}

pub fn progress(app:&AppHandle, percent:f64, stage:&str, speed:&str, eta:&str) {
    let Some(id) = current() else { return };
    let q = app.state::<Queue>();
    let mut data = q.data.lock().unwrap();
    if let Some(t) = data.tasks.iter_mut().find(|t|t.id == id && t.status == "running") {
        if process::cancelled() { return; }
        t.percent = percent;
        t.stage = stage.into();
        t.speed = speed.into();
        t.eta = eta.into();
        // Do not serialize every thumbnail, format and log for each progress tick.
        let _ = app.emit("task-progress", Progress { id:&id, percent, stage, speed, eta });
    }
}
pub fn restore(data:&mut Snapshot){bili::clamp(&mut data.settings);bili::settings_changed(data,0);for task in &mut data.tasks {if matches!(task.status.as_str(),"running"|"queued"|"pausing"|"paused"){task.status="interrupted".into();task.stage="待恢复".into();}}data.paused=false;}
pub fn init(app:&AppHandle){let store=app_data_dir(app).join("queue.json");let mut data:Snapshot=fs::read(&store).ok().and_then(|v|serde_json::from_slice(&v).ok()).unwrap_or_default();restore(&mut data);app.manage(Queue{data:Mutex::new(data),running:Mutex::new(HashMap::new()),transcode:Mutex::new(()),tools:std::sync::RwLock::new(()),store,closing:AtomicBool::new(false)});let handle = app.clone();
    let worker = thread::spawn(move || loop {
        // Wake immediately on enqueue/resume. Periodically retry after tool updates.
        thread::park_timeout(Duration::from_secs(1));
        reuse::prune();
        dispatch(&handle, false, None, None);
    });
    app.manage(Dispatcher(worker.thread().clone()));
}
pub(super) fn youtube_task(t: &Task) -> bool {
    t.kind == "download" && (t.downloaded.is_none() || t.subtitle_pending || t.settings.subtitles.enabled)
        && youtube::is_link(&t.source)
}

#[tauri::command]
pub fn retry_youtube_queue(app: AppHandle, task_id: Option<String>, revision: Option<u64>) -> Result<(), String> {
    if revision.is_some() && task_id.is_none() { return Err("未选中原下载任务".into()); }
    if dispatch(&app, true, task_id.as_deref(), revision) { Ok(()) }
    else { Err("请确认队列已继续、有空闲下载位置且有等待中的 YouTube 任务。".into()) }
}

fn dispatch(app: &AppHandle, trial: bool, target: Option<&str>, revision: Option<u64>) -> bool {
    let q = app.state::<Queue>();
    let Ok(_tools) = q.tools.try_read() else { return false };
    let mut d = q.data.lock().unwrap();
    if d.bili_guard.refresh(bili::now(), bili::local_day()) {
        publish(app, &q, &mut d, true);
    }
    if d.paused || crate::app_update::installing() || q.closing.load(Ordering::Relaxed) { return false; }
    let mut running = q.running.lock().unwrap();
    let downloads = d.tasks.iter().filter(|t| running.contains_key(&t.id) && t.kind == "download" &&
        (t.downloaded.is_none() || t.subtitle_pending)).count();
    let transcodes = d.tasks.iter().filter(|t| running.contains_key(&t.id) && t.kind == "transcode").count();
    let limit = d.settings.concurrency.clamp(1, 4);
    let bili_open = d.bili_guard.can_start(&d.settings, bili::active(&d, &running));
    let hold = youtube::youtube_status();
    if trial && (hold.reason.is_none() || hold.retrying) { return false; }
    let Some(index) = d.tasks.iter().position(|t| {
        if t.status != "queued" || running.contains_key(&t.id) { return false; }
        if target.is_some_and(|id| id != t.id) { return false; }
        if !bili_open && bili::task(t) { return false; }
        if trial && !youtube_task(t) { return false; }
        if !trial && hold.reason.is_some() && youtube_task(t) { return false; }
        if t.kind == "download" { downloads < limit } else { transcodes < 1 }
    }) else { return false };
    let t = &mut d.tasks[index];
    let Ok(permit) = youtube::begin_checked(app, youtube_task(t), trial, revision) else { return false };
    t.status = "running".into();
    t.stage = "正在准备".into();
    let task = t.clone();
    let flag = Arc::new(AtomicBool::new(false));
    running.insert(task.id.clone(), flag.clone());
// A saved queued task is restored as interrupted just like a running task.
publish(app,&q,&mut d,false);drop(d);drop(running);let app=app.clone();thread::spawn(move||{TASK.with(|v|*v.borrow_mut()=Some(task.id.clone()));process::set_cancel(Some(flag.clone()));let q=app.state::<Queue>();let _guard=q.tools.read().unwrap();let is_bili = bili::task(&task);
let mut saved_media = false;
let result = execute(&app, task.clone(), &mut saved_media);
if is_bili && result.as_ref().is_err_and(|e| is_bili_412(e)) {
    bili::block(&app);
}
let outcome = youtube::finish(&app, permit, &result);
// Complete under the same data lock used by pause/resume/cancel. A fast
// resume cannot dispatch this task until its old worker has stopped.
let mut data=q.data.lock().unwrap();
let queue_paused=data.paused;
let site_paused=is_bili && data.bili_guard.blocked;
if let Some(t)=data.tasks.iter_mut().find(|t|t.id==task.id){
    match result {
        Ok(output)=>{t.subtitle_pending=false;t.name_conflict=None;t.output=Some(output);t.status="done".into();t.stage="已完成".into();t.percent=100.;t.error.clear()},
        Err(e)=>{
            if flag.load(Ordering::Relaxed) {
                if q.closing.load(Ordering::Relaxed){t.status="interrupted".into();t.stage="待恢复".into()}
                else if t.status=="pausing" {
                    t.status=if queue_paused{"paused"}else{"queued"}.into();
                    t.stage=if site_paused{"B 站已暂停"}else if t.subtitle_pending{"已暂停，继续后重新获取字幕"}else if t.kind=="transcode"||t.downloaded.is_some(){"已暂停，继续后重新转码"}else{"已暂停"}.into();
                } else {t.status="cancelled".into();t.stage="已取消".into()}
                t.error.clear();
            } else if outcome.held || site_paused {
                // Keep the item and any completed video. A single trial will resume
                // this step, including a pending subtitle request, without an error storm.
                t.status = "queued".into();
                t.stage = "等待继续".into();
                t.error.clear();
            } else if let Some(conflict)=engine::parse_conflict(&e) {
                t.status="awaiting_name".into();t.stage="等待选择文件名".into();t.name_conflict=Some(conflict);t.error.clear();
            } else {t.status="error".into();t.stage=if t.subtitle_pending{"视频已保存，字幕失败"}else if t.downloaded.is_some(){"下载成功，转码失败"}else{"失败"}.into();t.error=e}
        }
    }
    t.speed.clear();t.eta.clear();
}
q.running.lock().unwrap().remove(&task.id);
if is_bili {
    let active = bili::active(&data, &q.running.lock().unwrap());
    bili::finished(&mut data, active, saved_media);
}
publish(&app,&q,&mut data,true);
drop(data);
outcome.notify(&app, &task.source, youtube::Origin::Task(&task.id), flag);
process::set_cancel(None);TASK.with(|v|*v.borrow_mut()=None);});
true
}
fn execute(app:&AppHandle,mut task:Task,saved_media:&mut bool)->Result<DownloadResult,String>{
    let _folder = if let Some(season) = &task.season {
        let guard = season.open(&task.settings.output_dir)?;
        if let Some(output) = &task.downloaded {
            if !season.matches_file(Path::new(&task.settings.output_dir), Path::new(&output.output_path)) {
                return Err("找不到本集的原始下载文件，请重新添加。".into());
            }
        }
        Some(guard)
    } else { None };
    if task.kind=="transcode" {return transcode(app,&task,&task.source)}
    if task.settings.output_mode=="subtitles" {return crate::subtitles::download(app,&task.source,&task.settings,None,task.season.as_ref())}
    if let Some(downloaded)=task.downloaded.clone(){let output=if task.subtitle_pending{downloaded}else{transcode(app,&task,&downloaded.output_path)?};return finish_subtitles(app,&task,output)}
    let route = task.settings.network.resolve(&task.source)?;
    let proxy = route.as_deref();
    let new_metadata = task.metadata.is_none();
    let metadata=match task.metadata.take(){Some(m)=>m,None=>{progress(app,0.,"正在解析","","");let (mut m, info) = probe_metadata_core(app, &task.source, proxy, Some(&task.settings.cookies_browser), None, ProbeMode::Quick)?;
        // Batch jobs don't need to wait for artwork. Keep Vimeo audio detection for mux selection.
        if m.extractor.to_ascii_lowercase().contains("vimeo") {
            audio_probe::enrich(app, &info, &mut m.formats, proxy);
        }
        m
    }};
    let audio_only=task.settings.output_mode=="audio";

    let resolved=select_download_formats(&metadata,task.settings.quality_height,task.video_format_id.as_deref(),task.audio_format_id.as_deref(),&SaveStrategy::Auto);
    let video = resolved.video.map(|f| f.format_id.clone());
    let audio = resolved.audio.map(|f| f.format_id.clone());
    if new_metadata || task.video_format_id != video || task.audio_format_id != audio {
        edit(app, &task.id, |t| {
            if new_metadata {
                t.title = metadata.title.clone();
                t.metadata = Some(metadata.clone());
            }
            t.video_format_id = video;
            t.audio_format_id = audio;
        }, true);
    }
    let request=DownloadRequest{filename_codecs:task.settings.filename_codecs,filename_suffix:task.settings.filename_suffix,conflict_action:task.conflict_action.clone(),audio_only,url:task.source.clone(),output_dir:task.settings.output_dir.clone(),proxy:proxy.map(str::to_string),cookies_browser:Some(task.settings.cookies_browser.clone()),cookies_file:None,quality_height:task.settings.quality_height,video_format_id:if audio_only{None}else{task.video_format_id.clone()},audio_format_id:task.audio_format_id.clone(),save_strategy:SaveStrategy::Auto,metadata:Some(metadata)};
    let output = match task.season.as_ref() {
        Some(season) => engine::download_numbered(app.clone(), request, season)?,
        None => download_video_blocking(app.clone(), request)?,
    };
    // Record the actual media transfer once. Subtitle and local transcode
    // retries reuse task.downloaded and must not count the same video again.
    *saved_media = !output.skipped;
    let compatible=task.settings.output_mode=="compatible"&&(output.selected_vcodec.as_deref().map(|c|!c.starts_with("avc1")&&!c.starts_with("h264")).unwrap_or(true)||output.container!="mp4");
    let output=if compatible {edit(app,&task.id,|t|t.downloaded=Some(output.clone()),true);transcode(app,&task,&output.output_path)?}else{output};
    finish_subtitles(app,&task,output)
}
fn finish_subtitles(app:&AppHandle,task:&Task,mut output:DownloadResult)->Result<DownloadResult,String>{
    if task.settings.subtitles.enabled {
        edit(app,&task.id,|t|{t.downloaded=Some(output.clone());t.subtitle_pending=true},true);
        let subtitles=crate::subtitles::download(app,&task.source,&task.settings,Some(Path::new(&output.output_path)),task.season.as_ref())?;
        output.skipped=false;output.log.push_str("\n");output.log.push_str(&subtitles.log);
    }Ok(output)
}
fn transcode(app:&AppHandle,task:&Task,input:&str)->Result<DownloadResult,String>{progress(app,0.,"等待转码位置","","");let q=app.state::<Queue>();let guard=loop{if process::cancelled(){return Err("任务已取消".into())}if let Ok(g)=q.transcode.try_lock(){break g}thread::sleep(Duration::from_millis(150));};let output_path=if task.kind=="transcode"&&!task.settings.batch_output_dir.is_empty(){Some(task.settings.batch_output_dir.clone())}else{None};let result=transcode_to_h264_blocking(app.clone(),TranscodeRequest{options:if task.kind=="transcode"{Some(task.settings.transcode.clone())}else{None},input_path:input.into(),output_path,quality_mode:Some(task.settings.quality_mode.clone()),delete_source:Some(!task.settings.keep_source)});drop(guard);result}

#[tauri::command]
pub fn clear_tasks(app: AppHandle, kind: String) -> Result<usize,String> {
    let q=app.state::<Queue>();
    let mut data=q.data.lock().unwrap();
    let running=q.running.lock().unwrap();
    let before=data.tasks.len();
    // Clearing history never cancels or removes unfinished work.
    data.tasks.retain(|t| t.kind!=kind || running.contains_key(&t.id) || !matches!(t.status.as_str(),"done"|"error"|"cancelled"));
    let removed=before-data.tasks.len();
    publish(&app,&q,&mut data,true);
    Ok(removed)
}
#[tauri::command] pub fn queue_snapshot(app:AppHandle)->Snapshot{app.state::<Queue>().data.lock().unwrap().clone()}
#[tauri::command] pub fn save_settings(app:AppHandle,mut settings:Settings)->Result<(),String>{settings.subtitles.validate()?;settings.network.validate()?;settings.concurrency=settings.concurrency.clamp(1,4);bili::clamp(&mut settings);let q=app.state::<Queue>();let mut d=q.data.lock().unwrap();d.settings=settings;
    let active = bili::active(&d, &q.running.lock().unwrap());
    bili::settings_changed(&mut d, active);
    publish(&app,&q,&mut d,true);if d.persistence_error.is_empty(){Ok(())}else{Err(d.persistence_error.clone())}}
impl ProbeResult {
    pub fn matches_source(&self, url: &str) -> bool {
        let source = if self.submitted_url.is_empty() { &self.webpage_url } else { &self.submitted_url };
        source == url || youtube::link_key(source) == youtube::link_key(url)
    }
}
#[derive(Deserialize)]
pub struct AddRequest {
    pub sources: Vec<String>,
    // Collection titles are for display until a worker resolves the actual video.
    pub titles: Option<Vec<String>>,
    pub season: Option<SeasonBatch>,
    pub kind: String,
    pub settings: Settings,
    pub metadata: Option<ProbeResult>,
    pub video_format_id: Option<String>,
    pub audio_format_id: Option<String>,
    pub start: bool,
}
impl Settings {
    // Verification UI preferences do not change the queued media or its output.
    fn task_key(&self) -> Option<String> {
        let mut settings = self.clone();
        // Scheduling limits are global and must not duplicate existing jobs.
        settings.bili_batch_size = 0;
        settings.bili_rest_minutes = 0;
        settings.bili_concurrency = 0;
        settings.auto_open_youtube = false;
        settings.download_after_verification = false;
        serde_json::to_string(&settings).ok()
    }
}

#[cfg(test)]
#[test]
fn verification_preferences_survive_upgrade_without_duplicating_tasks() {
    let legacy: Settings = serde_json::from_str(r#"{"concurrency":3}"#).unwrap();
    assert!(legacy.auto_open_youtube && legacy.download_after_verification);
    let mut changed = legacy.clone();
    changed.auto_open_youtube = false;
    changed.download_after_verification = false;
    let mut restored: Settings = serde_json::from_value(serde_json::to_value(changed).unwrap()).unwrap();
    assert!(!restored.auto_open_youtube && !restored.download_after_verification);
    assert_eq!(legacy.task_key(), restored.task_key());
    restored.quality_height = Some(720);
    assert_ne!(legacy.task_key(), restored.task_key());
}

impl AddRequest {
    // Validate the entire batch before mutating the queue or waking a worker.
    fn validate(&self) -> Result<(), String> {
        self.settings.subtitles.validate()?;
        if self.sources.len() > 1000 { return Err("每批最多 1000 个任务".into()); }
        if !matches!(self.kind.as_str(), "download" | "transcode") {
            return Err("无效任务类型".into());
        }
        if let Some(season) = &self.season {
            if self.kind != "download" { return Err("合集只支持下载任务".into()); }
            season.validate(self.sources.len())?;
        }
        if let Some(titles) = &self.titles {
            if titles.len() != self.sources.len() {
                return Err("视频标题与链接数量不一致".into());
            }
            if titles.iter().any(|s| s.chars().count() > 512 || s.contains('\0')) {
                return Err("合集中的视频标题无效或超过 512 个字符".into());
            }
        }
        if self.kind == "download" {
            self.settings.network.validate()?;
            if !Path::new(&self.settings.output_dir).is_dir() {
                return Err("保存目录不存在".into());
            }
        }
        for source in &self.sources {
            if self.kind == "download" {
                validate_url(source)?;
            } else if !Path::new(source).is_file() {
                return Err(format!("文件不存在：{source}"));
            }
        }
        Ok(())
    }

    fn prepare(mut self) -> Result<Self, String> {
        self.validate()?;
        if let Some(season) = &self.season {
            self.settings.output_dir = season.directory(&self.settings.output_dir)?;
        }
        Ok(self)
    }

    fn append_to(self, data: &mut Snapshot) -> usize {
        // Index a page once. Compare settings only for an active task whose URL
        // occurs on that page. Keep the first title and the original video order.
        let mut indices = HashMap::with_capacity(self.sources.len());
        for (index, source) in self.sources.iter().enumerate() {
            let prefix = self.season.as_ref().map(|season| season.prefix(index));
            indices.entry((youtube::link_key(source.trim()), prefix)).or_insert(index);
        }
        let settings_key = self.settings.task_key();
        let auto_collection = self.titles.is_some() && self.video_format_id.is_none() && self.audio_format_id.is_none();
        for task in &data.tasks {
            if !matches!(task.status.as_str(), "queued" | "running" | "pausing" | "paused" | "waiting" | "awaiting_name") {
                continue;
            }
            // A running collection item may already have its automatic stream IDs.
            if !auto_collection && (task.video_format_id != self.video_format_id || task.audio_format_id != self.audio_format_id) {
                continue;
            }
            let key = (youtube::link_key(&task.source), task.season.as_ref().map(Season::prefix));
            if indices.contains_key(&key) && task.settings.task_key() == settings_key {
                indices.remove(&key);
            }
        }
        let mut selected: Vec<_> = indices.into_values().collect();
        selected.sort_unstable();
        let added = selected.len();
        for index in selected {
            let source = self.sources[index].trim().to_owned();
            let metadata = self.metadata.as_ref().filter(|m| m.matches_source(&source)).cloned();
            let title = if let Some(m) = &metadata {
                m.title.clone()
            } else if self.kind == "transcode" {
                Path::new(&source).file_name().unwrap_or_default().to_string_lossy().into()
            } else {
                self.titles.as_ref().map(|titles| titles[index].trim())
                    .filter(|s| !s.is_empty()).map(|s| s.replace(char::is_control, " "))
                    .unwrap_or_else(|| source.clone())
            };
            data.tasks.push(Task {
                season: self.season.as_ref().map(|season| season.entry(index)),
                subtitle_pending: false, id: unique_id(), kind: self.kind.clone(), source, title,
                status: if self.start { "queued" } else { "waiting" }.into(),
                stage: "等待下载".into(), percent: 0., speed: String::new(), eta: String::new(),
                error: String::new(),
                created: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs(),
                settings: self.settings.clone(), metadata, video_format_id: self.video_format_id.clone(),
                audio_format_id: self.audio_format_id.clone(), output: None, downloaded: None,
                name_conflict: None, conflict_action: String::new(),
            });
        }
        added
    }
}

#[tauri::command]
pub fn add_tasks(app: AppHandle, request: AddRequest) -> Result<usize, String> {
    let request = request.prepare()?;
    let queue = app.state::<Queue>();
    let mut data = queue.data.lock().unwrap();
    if crate::app_update::installing() { return Err("软件正在升级，暂时无法添加任务。".into()); }
    let added = request.append_to(&mut data);
    if added > 0 { publish(&app, &queue, &mut data, true); }
    Ok(added)
}

#[cfg(test)]
mod collection_tests {
    use super::*;

    const A: &str = "https://www.bilibili.com/video/BV1234567890";
    const B: &str = "https://www.bilibili.com/video/BV0987654321";

    fn batch() -> AddRequest {
        serde_json::from_value(serde_json::json!({
            "sources": [B, A, B],
            "titles": ["  第二讲  ", "第一讲", "重复项"],
            "kind": "download",
            "settings": { "output_dir": std::env::temp_dir(), "quality_height": 1080 },
            "start": true
        })).unwrap()
    }

    #[test]
    fn titles_preserve_selection_order_without_starting_a_probe() {
        let mut data = Snapshot { paused: true, ..Default::default() };
        let request = batch();
        request.validate().unwrap();
        assert_eq!(request.append_to(&mut data), 2);
        assert!(data.paused);
        assert_eq!(data.tasks[0].source, B);
        assert_eq!(data.tasks[0].title, "第二讲");
        assert_eq!(data.tasks[1].source, A);
        assert_eq!(data.tasks[1].title, "第一讲");
        for task in &data.tasks {
            assert_eq!(task.status, "queued");
            assert_eq!(task.settings.quality_height, Some(1080));
            assert!(task.metadata.is_none() && task.video_format_id.is_none() && task.audio_format_id.is_none());
        }

        // A later page can overlap a running task that has already resolved streams.
        data.tasks[0].status = "running".into();
        data.tasks[0].video_format_id = Some("video-1".into());
        assert_eq!(batch().append_to(&mut data), 0);
        let mut different = batch();
        different.start = false;
        different.settings.quality_height = Some(720);
        assert_eq!(different.append_to(&mut data), 2);
        assert!(data.tasks[2..].iter().all(|t| t.status == "waiting"));
    }

    #[test]
    fn invalid_title_lists_and_invalid_sources_fail_batch_validation() {
        let mut request = batch();
        request.titles.as_mut().unwrap().pop();
        assert!(request.validate().is_err());
        request.titles.as_mut().unwrap().push("过".repeat(513));
        assert!(request.validate().is_err());
        request.titles.as_mut().unwrap()[2] = "bad\0title".into();
        assert!(request.validate().is_err());
        request.titles = None;
        request.sources[2] = "file:///private".into();
        assert!(request.validate().is_err());
        request.sources = vec![A.into(); 1001];
        assert!(request.validate().is_err());
    }

    #[test]
    fn ordinary_batches_still_distinguish_explicit_formats() {
        let mut data = Snapshot::default();
        let ordinary = || serde_json::from_value::<AddRequest>(serde_json::json!({
            "sources": [A], "kind": "download", "start": false,
            "settings": { "output_dir": std::env::temp_dir() }
        })).unwrap();
        assert_eq!(ordinary().append_to(&mut data), 1);
        assert_eq!(data.tasks[0].title, A);
        assert_eq!(ordinary().append_to(&mut data), 0);
        let mut explicit = ordinary();
        explicit.video_format_id = Some("other".into());
        assert_eq!(explicit.append_to(&mut data), 1);
    }
}

#[tauri::command] pub fn task_action(app:AppHandle,id:String,action:String)->Result<(),String>{let q=app.state::<Queue>();let mut d=q.data.lock().unwrap();if action=="pause"{
    d.paused=true;
    let running=q.running.lock().unwrap();
    for t in &mut d.tasks {
        if let Some(flag)=running.get(&t.id){
            // Do not turn an already requested cancellation into a pause.
            if !flag.load(Ordering::Relaxed){t.status="pausing".into();t.stage="正在暂停".into();t.speed.clear();t.eta.clear();flag.store(true,Ordering::Relaxed);}
        }
    }
} else if action=="resume_paused" {
    d.paused=false;
    for t in &mut d.tasks {
        if t.status=="paused" { t.status="queued".into(); }
    }
} else if action=="start_waiting" {
    let blocked = d.bili_guard.blocked;
    for t in &mut d.tasks {
        if blocked && bili::task(t) { continue; }
        if t.kind==id && matches!(t.status.as_str(),"waiting"|"interrupted") {
            t.status="queued".into();
        }
    }
}else{let i=d.tasks.iter().position(|t|t.id==id).ok_or("找不到任务")?;
    if matches!(action.as_str(), "retry" | "start") && d.bili_guard.blocked && bili::task(&d.tasks[i]) {
        return Err("请先手动恢复 B 站，再开始该任务。".into());
    }
    match action.as_str(){"start" if d.tasks[i].status=="waiting"=>{d.tasks[i].status="queued".into();},"name_suffix"|"name_number"=>{if d.tasks[i].status!="awaiting_name"||q.running.lock().unwrap().contains_key(&id){return Err("任务仍在准备，请稍后选择".into())}d.tasks[i].conflict_action=if action=="name_suffix"{"suffix"}else{"number"}.into();d.tasks[i].name_conflict=None;d.tasks[i].status="queued".into();},"cancel"=>{if let Some(flag)=q.running.lock().unwrap().get(&id){flag.store(true,Ordering::Relaxed);d.tasks[i].status="running".into();d.tasks[i].stage="正在取消".into()}else{d.tasks[i].status="cancelled".into();d.tasks[i].stage="已取消".into()}},"retry"=>{if q.running.lock().unwrap().contains_key(&id){return Err("任务仍在运行".into())}d.tasks[i].status="queued".into();d.tasks[i].error.clear();d.tasks[i].percent=0.;if d.tasks[i].downloaded.is_none(){d.tasks[i].metadata=None}},"remove"=>{if q.running.lock().unwrap().contains_key(&id){return Err("请先取消任务".into())}d.tasks.remove(i);},_=>return Err("无效操作".into())}}publish(&app,&q,&mut d,true);Ok(())}
