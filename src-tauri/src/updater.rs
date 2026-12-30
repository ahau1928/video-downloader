use crate::*;
use std::time::Duration;

pub fn tool_root(app:&AppHandle)->PathBuf{app_data_dir(app).join("tools")}
const BUNDLED: &str = "@bundled";

fn tool_file(app: &AppHandle, dir: &str, name: &str) -> PathBuf {
    if dir == BUNDLED {
        resource_path(app, &format!("bin/{name}.exe"))
    } else {
        tool_root(app).join(dir).join(format!("{name}.exe"))
    }
}

pub fn managed_path(app: &AppHandle, tool: &str) -> Option<PathBuf> {
    let data: Value = serde_json::from_slice(&fs::read(tool_root(app).join("active.json")).ok()?).ok()?;
    let key = if tool == "ffprobe" { "ffmpeg" } else { tool };
    let entry = data.get(key)?;
    let dir = entry.get("directory")?.as_str()?;
    if dir.contains(['/', '\\']) || matches!(dir, "." | ".." | "") { return None; }
    // Existing installs may still point at a copy of the old self-extracting binary.
    if tool == "yt-dlp" && dir != BUNDLED && entry["source"].as_str().is_some_and(|s|s.ends_with("/yt-dlp.exe")) {
        let bundled: Value = serde_json::from_str(include_str!("../resources/bin/bundled-tools.json")).ok()?;
        if entry["version"] == bundled[key]["version"] { return None; }
    }
    let path = tool_file(app, dir, tool);
    path.is_file().then_some(path)
}

fn initialize(app: &AppHandle) -> Result<(), String> {
    let root = tool_root(app);
    let active = root.join("active.json");
    if active.is_file() { return Ok(()); }
    // The installer already owns this complete runtime. Avoid copying 300+ MB on first use.
    let mut manifest: Value = serde_json::from_slice(
        &fs::read(resource_path(app, "bin/bundled-tools.json")).map_err(|e|e.to_string())?
    ).map_err(|e|e.to_string())?;
    for entry in manifest.as_object_mut().ok_or("内置工具清单无效")?.values_mut() {
        entry["directory"] = BUNDLED.into();
    }
    atomic_json(&active, &manifest)
}
pub fn resource_path(app: &AppHandle, relative: &str) -> PathBuf {
    let bundled = app.path().resource_dir().map(|dir| dir.join(relative)).unwrap_or_default();
    #[cfg(debug_assertions)]
    if !bundled.is_file() {
        return PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources").join(relative);
    }
    bundled
}
#[tauri::command]pub async fn manage_tools(app:AppHandle,action:String,only:String)->Result<Value,String>{tauri::async_runtime::spawn_blocking(move||manage(&app,&action,&only)).await.map_err(|e|e.to_string())?}
pub fn manage(app:&AppHandle,action:&str,only:&str)->Result<Value,String>{if !matches!(action,"check"|"update"|"rollback"){return Err("无效更新操作".into())}if !matches!(only,"all"|"yt-dlp"|"ffmpeg"|"deno"){return Err("无效工具".into())}static UPDATES:std::sync::OnceLock<Mutex<()>>=std::sync::OnceLock::new();
let _update=UPDATES.get_or_init(||Mutex::new(())).try_lock().map_err(|_|"工具正在使用：另一个更新操作尚未完成")?;
let q=app.state::<queue::Queue>();
{let _guard=q.tools.try_write().map_err(|_|"工具正在使用，请等待解析、下载或转码完成")?;initialize(app)?;}
let root=tool_root(app);
if action=="update" && root.join("pending.json").is_file(){activate_pending(app)?;return Ok(serde_json::json!({"activated":true}))}
if action=="rollback"{let _guard=q.tools.try_write().map_err(|_|"工具正在使用，请等待解析、下载或转码完成")?;
if !q.running.lock().unwrap().is_empty(){return Err("请在任务结束后更新工具".into())}
// A rollback explicitly supersedes any previously prepared update.
let _=fs::remove_file(root.join("pending.json"));let previous:Value=serde_json::from_slice(&fs::read(root.join("previous.json")).map_err(|_|"没有可恢复的上一版本")?).map_err(|e|e.to_string())?;for tool in ["yt-dlp","ffmpeg","deno"]{let dir=previous[tool]["directory"].as_str().ok_or("无效恢复记录")?;if dir.contains(['/', '\\'])||dir==".."{return Err("无效恢复路径".into())}let exe=tool_file(app,dir,tool);let arg=if tool=="ffmpeg"{"-version"}else{"--version"};process::run(&exe,vec![arg.into()],Duration::from_secs(20),|_|{})?;}let current:Value=serde_json::from_slice(&fs::read(root.join("active.json")).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;atomic_json(&root.join("active.json"),&previous)?;atomic_json(&root.join("previous.json"),&current)?;return Ok(serde_json::json!({"restored":true}))}
let settings=q.data.lock().unwrap().settings.clone();let mut args=vec!["-NoProfile".into(),"-NonInteractive".into(),"-ExecutionPolicy".into(),"Bypass".into(),"-File".into(),resource_path(app,"fetch-tools.ps1").into_os_string(),"-Destination".into(),root.into_os_string(),"-Only".into(),only.into()];if let Some(proxy)=settings.network.resolve("https://github.com/")?{args.extend(["-Proxy".into(),proxy.into()]);}else{args.push("-Direct".into())}if action=="check"{args.push("-CheckOnly".into())}else{args.push("-PrepareOnly".into())}let _=app.emit("tools-status","正在连接发布源并校验工具");let result=process::run(Path::new("powershell.exe"),args,Duration::from_secs(1800),|_|{})?;let value=serde_json::from_str(result.stdout.trim()).map_err(|e|format!("更新结果解析失败：{e}\n{}",result.stdout))?;if action=="update"{activate_pending(app)?;}let _=app.emit("tools-status","工具检查完成");Ok(value)}
pub fn start_auto(app:&AppHandle){let app=app.clone();thread::spawn(move||{thread::sleep(Duration::from_secs(12));for _ in 0..120 {if !app.state::<queue::Queue>().data.lock().unwrap().settings.auto_update{return}match manage(&app,"update","all"){Ok(_)=>{let _=app.emit("tools-status","自动更新检查完成");return},Err(e) if e.contains("正在使用")||e.contains("任务结束")=>thread::sleep(Duration::from_secs(30)),Err(e)=>{let _=app.emit("tools-status",format!("自动更新未完成：{e}"));return}}}});}

// Downloaded tools live in new version directories. Only manifest activation needs exclusivity.
fn activate_pending(app:&AppHandle)->Result<(),String>{
    let root=tool_root(app);let pending=root.join("pending.json");if !pending.is_file(){return Ok(())}
    let q=app.state::<queue::Queue>();let _guard=q.tools.try_write().map_err(|_|"工具正在使用，新版已下载，将在任务结束后切换")?;
    if !q.running.lock().unwrap().is_empty(){return Err("新版已下载，请在任务结束后更新工具".into())}
    let next:Value=serde_json::from_slice(&fs::read(&pending).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
    for name in ["yt-dlp","ffmpeg","deno"]{
        let dir=next[name]["directory"].as_str().ok_or("无效工具更新记录")?;
        if dir.contains(['/', '\\'])||dir=="."||dir==".."||!tool_file(app,dir,name).is_file(){return Err("无效工具更新路径".into())}
    }
    let current:Value=serde_json::from_slice(&fs::read(root.join("active.json")).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
    atomic_json(&root.join("previous.json"),&current)?;atomic_json(&root.join("active.json"),&next)?;
    let _=fs::remove_file(pending);Ok(())
}

#[cfg(debug_assertions)]
pub fn self_test(app:&AppHandle)->Result<(),String>{
    let root=tool_root(app);fs::create_dir_all(&root).map_err(|e|e.to_string())?;
    let active=root.join("active.json");let saved=fs::read(&active).ok();
    let mut old=serde_json::json!({});let mut next=serde_json::json!({});
    for name in ["yt-dlp","ffmpeg","deno"]{
        let dir=format!("fixture-{name}");fs::create_dir_all(root.join(&dir)).map_err(|e|e.to_string())?;
        fs::write(root.join(&dir).join(format!("{name}.exe")),b"fixture").map_err(|e|e.to_string())?;
        old[name]=serde_json::json!({"version":"old","directory":dir});next[name]=serde_json::json!({"version":"new","directory":dir});
    }
    atomic_json(&active,&old)?;atomic_json(&root.join("pending.json"),&next)?;
    let q=app.state::<queue::Queue>();
    {let _reader=q.tools.read().unwrap();if activate_pending(app).is_ok(){return Err("工具使用期间错误地切换了版本".into())}}
    let blocked:Value=serde_json::from_slice(&fs::read(&active).unwrap()).unwrap();
    if blocked!=old{return Err("更新准备阶段修改了正在使用的工具清单".into())}
    activate_pending(app)?;
    let changed:Value=serde_json::from_slice(&fs::read(&active).unwrap()).unwrap();
    let previous:Value=serde_json::from_slice(&fs::read(root.join("previous.json")).unwrap()).unwrap();
    if changed!=next||previous!=old||root.join("pending.json").exists(){return Err("空闲切换或回滚清单不正确".into())}
    if let Some(bytes)=saved{fs::write(active,bytes).map_err(|e|e.to_string())?}else{let _=fs::remove_file(active);}
    Ok(())
}
