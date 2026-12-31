use crate::*;
use std::time::Duration;

const BUNDLED: &str = "@bundled";
const GROUPS: [&str; 3] = ["yt-dlp", "ffmpeg", "deno"];
static UPDATES: Mutex<()> = Mutex::new(());

pub fn updating() -> bool {
    UPDATES.try_lock().is_err()
}

pub fn tool_root(app: &AppHandle) -> PathBuf {
    app_data_dir(app).join("tools")
}

pub fn resource_path(app: &AppHandle, relative: &str) -> PathBuf {
    let bundled = app.path().resource_dir().map(|dir| dir.join(relative)).unwrap_or_default();
    #[cfg(debug_assertions)]
    if !bundled.is_file() {
        return PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources").join(relative);
    }
    bundled
}

fn key(tool: &str) -> &str {
    if tool == "ffprobe" { "ffmpeg" } else { tool }
}

fn read_manifest(path: &Path) -> Option<Value> {
    let data: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    data.is_object().then_some(data)
}

fn current_manifest(root: &Path) -> Option<Value> {
    // The backup mirrors the *current* selection. previous.json is reserved for
    // intentional rollback and may contain a much older but still valid build.
    ["active.json", "active.backup.json", "previous.json"].iter()
        .find_map(|name| read_manifest(&root.join(name)))
}

fn valid_dir(dir: &str) -> bool {
    dir == BUNDLED || (!dir.is_empty() && dir.len() <= 200 && !dir.starts_with('.')
        && !dir.ends_with('.') && dir.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
}

fn group_dir(app: &AppHandle, entry: &Value) -> Option<PathBuf> {
    let dir = entry["directory"].as_str()?;
    if !valid_dir(dir) { return None; }
    if dir == BUNDLED {
        resource_path(app, "bin/bundled-tools.json").parent().map(Path::to_owned)
    } else {
        Some(tool_root(app).join(dir))
    }
}

fn present(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
}

fn complete(dir: &Path, group: &str, standalone: bool) -> bool {
    if !present(&dir.join(format!("{group}.exe"))) { return false; }
    match group {
        "ffmpeg" => present(&dir.join("ffprobe.exe")),
        "yt-dlp" => standalone || present(&dir.join("_internal/base_library.zip")),
        "deno" => true,
        _ => false,
    }
}

fn usable_dir(app: &AppHandle, group: &str, entry: &Value) -> Option<PathBuf> {
    let dir = group_dir(app, entry)?;
    // Legacy self-extracting updates were single executables. A current zip
    // distribution must not accidentally mix with another build's runtime.
    let standalone = entry["directory"] != BUNDLED
        && entry["source"].as_str().is_some_and(|s| s.ends_with("/yt-dlp.exe"));
    complete(&dir, group, standalone).then_some(dir)
}

pub fn managed_path(app: &AppHandle, tool: &str) -> Option<PathBuf> {
    let data = current_manifest(&tool_root(app))?;
    let dir = usable_dir(app, key(tool), &data[key(tool)])?;
    Some(dir.join(format!("{tool}.exe")))
}

fn version_token<'a>(tool: &str, line: &'a str) -> Option<&'a str> {
    let mut parts = line.split_whitespace();
    match tool {
        "ffmpeg" | "ffprobe" if parts.next()? == tool && parts.next()? == "version" => parts.next(),
        "deno" if parts.next()? == "deno" => parts.next(),
        "yt-dlp" => parts.next(),
        _ => None,
    }
}

fn probe(file: &Path, tool: &str) -> Result<(String, String), String> {
    let arg = if key(tool) == "ffmpeg" { "-version" } else { "--version" };
    let result = process::run(file, vec![arg.into()], Duration::from_secs(15), |_| {})?;
    let display = result.stdout.lines().next().unwrap_or("").trim().to_owned();
    let version = version_token(tool, &display).ok_or_else(|| format!("无法识别 {tool} 版本"))?;
    Ok((version.to_owned(), display))
}

fn short_version(tool: &str, raw: &str) -> String {
    if key(tool) == "ffmpeg" {
        for suffix in ["-essentials_build", "-full_build"] {
            if let Some((v, _)) = raw.split_once(suffix) { return v.to_owned(); }
        }
    }
    raw.to_owned()
}

fn inspect(app: &AppHandle, group: &str, entry: &Value) -> Result<Value, String> {
    let dir = usable_dir(app, group, entry).ok_or_else(|| format!("{group} 组件不完整"))?;
    let (raw, display) = probe(&dir.join(format!("{group}.exe")), group)?;
    if group == "ffmpeg" && probe(&dir.join("ffprobe.exe"), "ffprobe")?.0 != raw {
        return Err("FFmpeg 和 FFprobe 的版本不一致".into());
    }
    let mut live = if entry["directory"] == BUNDLED { bundled() } else { entry.clone() };
    if let Some(fields) = live.as_object_mut() { fields.remove("unavailable"); }
    live["version"] = short_version(group, &raw).into();
    live["display"] = display.into();
    Ok(live)
}

fn bundled() -> Value {
    // NSIS deliberately preserves working groups, including user replacements.
    // The factory manifest is not evidence of the version installed on disk.
    serde_json::json!({"directory": BUNDLED})
}

pub fn bundled_ready(app: &AppHandle) -> bool {
    resource_path(app, "bin/bundled-tools.json").is_file()
        && GROUPS.iter().all(|group| inspect(app, group, &bundled()).is_ok())
}

fn fallback_version(file: &Path, tool: &str) -> Option<String> {
    // Cache only the informational version of an inactive fallback. Selection,
    // upgrade and rollback decisions always perform a real validation.
    use std::{collections::HashMap, sync::OnceLock, time::SystemTime};
    type Cache = HashMap<PathBuf, (SystemTime, u64, String)>;
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let file_info = file.metadata().ok()?;
    let modified = file_info.modified().ok()?;
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some((time, bytes, version)) = cache.lock().ok()?.get(file) {
        if modified == *time && file_info.len() == *bytes { return Some(version.clone()); }
    }
    let version = short_version(tool, &probe(file, tool).ok()?.0);
    cache.lock().ok()?.insert(file.to_owned(), (modified, file_info.len(), version.clone()));
    Some(version)
}

pub fn status(app: &AppHandle, tool: &str) -> ToolStatus {
    let file = resolve_tool(app, tool);
    let bundled = resource_path(app, &format!("bin/{tool}.exe"));
    let result = probe(&file, tool);
    let (source, bundled_version) = if file == bundled {
        ("安装目录".into(), result.as_ref().ok().map(|(raw, _)| short_version(tool, raw)))
    } else {
        let source = if file.starts_with(tool_root(app)) { "独立更新" } else { "系统环境" };
        (source.into(), fallback_version(&bundled, tool))
    };
    match result {
        Ok((_, display)) => ToolStatus {
            source, bundled_version, available: true, version: Some(display), message: None,
        },
        Err(message) => ToolStatus {
            source, bundled_version, available: false, version: None, message: Some(message),
        },
    }
}

fn save_active(root: &Path, value: &Value) -> Result<(), String> {
    atomic_json(&root.join("active.json"), value)?;
    // Once the selection is live, a mirror write failure must not report that
    // the switch failed. It will be retried at the next check.
    let _ = atomic_json(&root.join("active.backup.json"), value);
    Ok(())
}

fn initialize(app: &AppHandle) -> Result<(), String> {
    let root = tool_root(app);
    let active = read_manifest(&root.join("active.json"));
    let backup = read_manifest(&root.join("active.backup.json"));
    let previous = read_manifest(&root.join("previous.json"));
    let mut live = serde_json::json!({});
    for group in GROUPS {
        let mut selected = None;
        for record in [&active, &backup, &previous].into_iter().flatten() {
            let entry = &record[group];
            if entry["directory"] == BUNDLED { break; }
            if let Ok(entry) = inspect(app, group, entry) {
                selected = Some(entry);
                break;
            }
        }
        // An absent or broken group may be repaired by downloading a verified
        // release. A working build with an unknown version is preserved.
        live[group] = selected.or_else(|| inspect(app, group, &bundled()).ok())
            .unwrap_or_else(|| serde_json::json!({"directory":BUNDLED, "version":"", "unavailable":true}));
    }
    if active.as_ref() != Some(&live) || backup.as_ref() != Some(&live) {
        let q = app.state::<queue::Queue>();
        let _guard = q.tools.try_write().map_err(|_| "工具正在使用，请等待解析、下载或转码完成")?;
        save_active(&root, &live)?;
    }
    Ok(())
}

// Match Get-ToolVersion in fetch-tools.ps1. Pending updates can predate this
// application upgrade or a manual tool replacement, so recheck at activation.
fn numeric_version(group: &str, version: &str) -> Option<[u32; 4]> {
    let version = if group == "deno" { version.strip_prefix('v').unwrap_or(version) } else { version };
    let parts: Vec<_> = version.split('.').collect();
    match group {
        "ffmpeg" if (2..=3).contains(&parts.len()) => (),
        "deno" if parts.len() == 3 => (),
        "yt-dlp" if (3..=4).contains(&parts.len()) && parts[0].len() == 4
            && parts[1].len() <= 2 && parts[2].len() <= 2 => (),
        _ => return None,
    }
    let mut values = [0; 4];
    for (i, part) in parts.iter().enumerate() {
        if !part.bytes().all(|b| b.is_ascii_digit()) { return None; }
        values[i] = part.parse().ok()?;
    }
    Some(values)
}

fn newer(group: &str, current: &Value, proposed: &Value) -> bool {
    let Some(new) = proposed["version"].as_str().and_then(|v| numeric_version(group, v)) else { return false };
    current["unavailable"] == true || current["version"].as_str()
        .and_then(|v| numeric_version(group, v)).is_some_and(|old| new > old)
}

fn rollback(app: &AppHandle) -> Result<Value, String> {
    let root = tool_root(app);
    let previous = read_manifest(&root.join("previous.json")).ok_or("没有可恢复的上一版本")?;
    let mut restored = serde_json::json!({});
    for group in GROUPS {
        restored[group] = inspect(app, group, &previous[group])?;
    }
    let q = app.state::<queue::Queue>();
    let _guard = q.tools.try_write().map_err(|_| "工具正在使用，请等待解析、下载或转码完成")?;
    if !q.running.lock().unwrap().is_empty() { return Err("请在任务结束后更新工具".into()); }
    let current = current_manifest(&root).ok_or("当前工具记录无效")?;
    // A successful explicit rollback supersedes a prepared upgrade.
    let pending = root.join("pending.json");
    if pending.exists() { fs::remove_file(pending).map_err(|e| e.to_string())?; }
    save_active(&root, &restored)?;
    atomic_json(&root.join("previous.json"), &current)?;
    Ok(serde_json::json!({"restored":true}))
}

#[tauri::command]
pub async fn manage_tools(app: AppHandle, action: String, only: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || manage(&app, &action, &only)).await.map_err(|e| e.to_string())?
}

pub fn manage(app: &AppHandle, action: &str, only: &str) -> Result<Value, String> {
    if !matches!(action, "check" | "update" | "rollback") { return Err("无效更新操作".into()); }
    if only != "all" && !GROUPS.contains(&only) { return Err("无效工具".into()); }
    let _update = UPDATES.try_lock().map_err(|_| "工具正在使用，另一个更新操作尚未完成")?;
    if crate::app_update::installing() { return Err("软件正在升级，请稍后再更新工具".into()); }
    let q = app.state::<queue::Queue>();
    // Never hold the tools write lock across a probe or network request.
    drop(q.tools.try_write().map_err(|_| "工具正在使用，请等待解析、下载或转码完成")?);
    initialize(app)?;
    if action == "rollback" { return rollback(app); }
    let root = tool_root(app);
    if action == "update" && root.join("pending.json").is_file() && activate_pending(app)? {
        return Ok(serde_json::json!({"activated":true}));
    }
    let settings = q.data.lock().unwrap().settings.clone();
    let mut args = vec!["-NoProfile".into(), "-NonInteractive".into(), "-ExecutionPolicy".into(),
        "Bypass".into(), "-File".into(), resource_path(app,"fetch-tools.ps1").into_os_string(),
        "-Destination".into(), root.into_os_string(), "-Only".into(), only.into()];
    if let Some(proxy) = settings.network.resolve("https://github.com/")? {
        args.extend(["-Proxy".into(), proxy.into()]);
    } else {
        args.push("-Direct".into());
    }
    args.push(if action == "check" { "-CheckOnly" } else { "-PrepareOnly" }.into());
    let _ = app.emit("tools-status", "正在连接发布源并校验工具");
    let result = process::run(Path::new("powershell.exe"), args, Duration::from_secs(1800), |_| {})?;
    let value = serde_json::from_str(result.stdout.trim()).map_err(|e| format!("更新结果解析失败：{e}"))?;
    if action == "update" { activate_pending(app)?; }
    let _ = app.emit("tools-status", "工具检查完成");
    Ok(value)
}

pub fn start_auto(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(12));
        for _ in 0..120 {
            if !app.state::<queue::Queue>().data.lock().unwrap().settings.auto_update { return; }
            match manage(&app, "update", "all") {
                Ok(_) => { let _ = app.emit("tools-status", "工具自动更新检查完成"); return; }
                Err(e) if e.contains("正在使用") || e.contains("任务结束") => thread::sleep(Duration::from_secs(30)),
                Err(e) => { let _ = app.emit("tools-status", format!("工具自动更新未完成：{e}")); return; }
            }
        }
    });
}

fn activation_candidate(app: &AppHandle, current: &Value, staged: &Value) -> Result<Value, String> {
    let mut next = current.clone();
    for group in GROUPS {
        let proposed = &staged[group];
        // The script writes a full snapshot, including unchanged entries. Do not
        // switch those entries back to an earlier bundle or a stale version.
        if proposed["directory"] == BUNDLED || proposed["directory"] == current[group]["directory"] {
            continue;
        }
        let verified = inspect(app, group, proposed)?;
        if newer(group, &current[group], &verified) { next[group] = verified; }
    }
    Ok(next)
}

fn activate_pending(app: &AppHandle) -> Result<bool, String> {
    let root = tool_root(app);
    let pending = root.join("pending.json");
    if !pending.is_file() { return Ok(false); }
    let q = app.state::<queue::Queue>();
    let busy = "工具正在使用，新版已下载，将在任务结束后切换";
    drop(q.tools.try_write().map_err(|_| busy)?);
    let current = current_manifest(&root).ok_or("当前工具记录无效")?;
    let next = read_manifest(&pending).ok_or_else(|| "工具更新清单无效".to_owned())
        .and_then(|staged| activation_candidate(app, &current, &staged))
        .inspect_err(|_| {
            // An invalid old pending record must not block future updates.
            let _ = fs::rename(&pending, root.join("pending.invalid.json"));
        })?;
    let _guard = q.tools.try_write().map_err(|_| busy)?;
    if !q.running.lock().unwrap().is_empty() { return Err("新版已下载，请在任务结束后更新工具".into()); }
    if current != next {
        atomic_json(&root.join("previous.json"), &current)?;
        save_active(&root, &next)?;
    }
    fs::remove_file(pending).map_err(|e| e.to_string())?;
    Ok(current != next)
}

#[cfg(debug_assertions)]
pub fn self_test(app: &AppHandle) -> Result<(), String> {
    if std::env::var_os("VIDEOTOOL_TEST_DIR").is_none() {
        return Err("工具自检需要独立测试目录".into());
    }
    let root = tool_root(app);
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    if !bundled_ready(app) { return Err("内置工具组验证失败".into()); }
    initialize(app)?;
    let active = root.join("active.json");
    let original = current_manifest(&root).ok_or("测试清单缺失")?;
    let mut old = original.clone();
    old["deno"] = serde_json::json!({"directory": BUNDLED, "version":"", "unavailable":true});
    let dir = root.join("fixture-deno");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("deno.exe");
    let source = resource_path(app, "bin/deno.exe");
    if !file.exists() {
        fs::hard_link(&source, &file).or_else(|_| fs::copy(&source, &file).map(|_| ()))
            .map_err(|e| e.to_string())?;
    }
    let mut next = original.clone();
    next["deno"]["directory"] = "fixture-deno".into();
    let mut newer_local = original.clone();
    newer_local["deno"]["version"] = "v998.0.0".into();
    let mut stale = next.clone();
    stale["deno"]["version"] = "v999.0.0".into();
    if activation_candidate(app, &newer_local, &stale)? != newer_local {
        return Err("过期待切换清单导致工具降级".into());
    }
    save_active(&root, &old)?;
    atomic_json(&root.join("pending.json"), &next)?;
    let q = app.state::<queue::Queue>();
    {
        let _reader = q.tools.read().unwrap();
        if activate_pending(app).is_ok() { return Err("工具使用期间错误地切换了版本".into()); }
    }
    if read_manifest(&active).as_ref() != Some(&old) {
        return Err("更新准备阶段修改了正在使用的工具清单".into());
    }
    activate_pending(app)?;
    if read_manifest(&active).as_ref() != Some(&next)
        || read_manifest(&root.join("previous.json")).as_ref() != Some(&old)
        || root.join("pending.json").exists() {
        return Err("空闲切换或回滚清单不正确".into());
    }
    fs::write(&active, b"{truncated").map_err(|e| e.to_string())?;
    initialize(app)?;
    if read_manifest(&active).as_ref() != Some(&next) { return Err("工具清单未从备份恢复".into()); }
    rollback(app)?;
    if read_manifest(&active).as_ref() != Some(&original) {
        return Err("手动回滚未重新验证安装目录实际版本".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn no_implicit_tool_downgrades_or_unrecognized_switches() {
        for (group, old, new, accept) in [
            ("ffmpeg", "9.1", "9.0.1", false),
            ("ffmpeg", "9.1", "9.1.0", false),
            ("ffmpeg", "9.9", "9.10", true),
            ("ffmpeg", "git-1213", "10.0", false),
            ("deno", "v2.9.10", "2.9.6", false),
            ("deno", "2.9.6", "v2.9.10", true),
            ("deno", "2.9.6", "v3.0.0-beta", false),
            ("yt-dlp", "2026.12.12", "2026.08.19", false),
            ("yt-dlp", "2026.09.01", "2026.10.01", true),
            ("yt-dlp", "2026.09.01.01", "2026.09.01", false),
        ] {
            assert_eq!(newer(group, &json!({"version":old}), &json!({"version":new})), accept);
        }
    }

    #[test]
    fn actual_versions_are_read_from_the_tool_output() {
        let token = version_token("ffmpeg", "ffmpeg version 9.1-essentials_build-www.gyan.dev Copyright").unwrap();
        assert_eq!(short_version("ffmpeg", token), "9.1");
        assert_eq!(version_token("ffprobe", "ffmpeg version 9.1"), None);
        assert_eq!(version_token("yt-dlp", "2026.12.12"), Some("2026.12.12"));
        assert_eq!(version_token("deno", "deno 2.9.10 (stable, release)"), Some("2.9.10"));
    }

    #[test]
    fn a_partial_group_cannot_be_selected() {
        let dir = std::env::temp_dir().join(queue::unique_id());
        fs::create_dir_all(dir.join("_internal")).unwrap();
        for file in ["ffmpeg.exe", "yt-dlp.exe"] { fs::write(dir.join(file), b"fixture").unwrap(); }
        assert!(!complete(&dir, "ffmpeg", false));
        assert!(!complete(&dir, "yt-dlp", false));
        assert!(complete(&dir, "yt-dlp", true));
        for file in ["ffprobe.exe", "_internal/base_library.zip"] {
            fs::write(dir.join(file), b"fixture").unwrap();
        }
        assert!(complete(&dir, "ffmpeg", false));
        assert!(complete(&dir, "yt-dlp", false));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn manifest_paths_stay_inside_tool_directory() {
        for dir in ["", ".", "..", "foo/../bar", "..\\bar", "\\foo", "C:", "D:foo", "foo."] {
            assert!(!valid_dir(dir));
        }
        assert!(valid_dir("ffmpeg-9.1-8a85bd0a"));
        assert!(valid_dir(BUNDLED));
    }
}
