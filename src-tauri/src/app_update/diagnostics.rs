//! Debug-only tests. No installer is ever launched by this module.
use super::*;
use serde_json::json;
use tauri_plugin_updater::UpdaterExt;

pub fn busy_test(app: &AppHandle) -> Result<(), String> {
    let command = |action:&str| app_update(app.clone(), action.to_string()).map(|s| s.phase);
    let ctl = app.state::<Controller>();
    let q = app.state::<queue::Queue>();
    let original = q.data.lock().unwrap().clone();
    let _lock = q.tools.read().unwrap();
    {
        let mut s = ctl.0.lock().unwrap();
        s.initialized = true;
        s.cache.release = Some(Release {
            version: "99.0.1".into(), date: String::new(),
            manifest: Some(json!({"version":"99.0.1","platforms":{"windows-x86_64":{
                "url":format!("{}/releases/download/v99.0.1/video-downloader_99.0.1_x64-setup.exe",release::HOME),
                "signature":"s".repeat(120)
            }}}))
        });
        s.status = s.cache.status();
    }
    q.data.lock().unwrap().settings.auto_app_update = false;
    if command("auto")? != "available" || command("install")? != "busy"
        || command("cancel")? != "available" || command("install")? != "busy"
        || command("wait")? != "waiting" || command("cancel")? != "available" {
        return Err("升级忙碌确认与取消流程异常".into());
    }
    thread::sleep(Duration::from_millis(520));
    let mut data = q.data.lock().unwrap();
    data.settings.auto_app_update = original.settings.auto_app_update;
    if data.bili_guard != original.bili_guard || data.paused != original.paused
        || installing() || command("status")? != "available" {
        return Err("已取消的软件升级改变了队列状态".into());
    }
    Ok(())
}

pub fn verify_packages(app: &AppHandle) -> bool {
    let Some(dir) = std::env::var_os("VIDEOTOOL_SIGNED_TEST") else { return false };
    if std::env::var_os("VIDEOTOOL_TEST_DIR").is_none() { return false; }
    for w in app.webview_windows().values() { let _ = w.hide(); }
    let root = PathBuf::from(dir);
    let handle = app.clone();
    thread::spawn(move || {
        let result = verify(&handle, &root);
        let report = json!({"success":result.is_ok(), "error":result.as_ref().err()});
        let _ = atomic_json(&app_data_dir(&handle).join("signature-test.json"), &report);
        handle.exit(if result.is_ok() {0} else {1});
    });
    true
}

fn verify(app: &AppHandle, root: &Path) -> Result<(), String> {
    let json:Value = serde_json::from_slice(&fs::read(root.join("latest.json")).map_err(|e|e.to_string())?)
        .map_err(|e|e.to_string())?;
    let version = env!("CARGO_PKG_VERSION");
    if json["version"] != version { return Err("清单版本错误".into()); }
    for (target,suffix) in [("windows-x86_64","setup"),("windows-x86_64-light","upgrade")] {
        let file = format!("video-downloader_{version}_x64-{suffix}.exe");
        let asset = &json["platforms"][target];
        if asset["url"] != format!("{}/releases/download/v{version}/{file}",release::HOME) {
            return Err("下载链接错误".into());
        }
        let mut bytes = fs::read(root.join(file)).map_err(|e|e.to_string())?;
        if asset["size"] != bytes.len() { return Err("文件大小错误".into()); }
        let standard = app.updater_builder().target(target).build().map_err(|e|e.to_string())?;
        if standard.restore_update(json.clone()).map_err(|e|e.to_string())?.is_some() {
            return Err("错误提供了同版本更新".into());
        }
        let verifier = app.updater_builder().target(target).version_comparator(|_,_| true)
            .build().map_err(|e|e.to_string())?;
        let update = verifier.restore_update(json.clone()).map_err(|e|e.to_string())?.ok_or("清单无效")?;
        update.verify(&bytes).map_err(|e|e.to_string())?;
        let mut forged = json.clone();
        forged["version"] = "99.1.2".into();
        let fake = standard.restore_update(forged).map_err(|e|e.to_string())?.ok_or("无效测试版本")?;
        if fake.verify(&bytes).is_ok(){ return Err("错误接受了错配的签名版本".into()); }
        bytes[1] ^= 1;
        if update.verify(&bytes).is_ok(){ return Err("错误接受了已损坏的安装包".into()); }
    }
    Ok(())
}
