//! Only a stable release from this project can supply an installer. Both
//! installers are independently signed; their versions are part of the signature.
use super::*;
use reqwest::{Client, redirect::Policy};
use semver::Version;
use tauri_plugin_updater::{UpdaterExt, Update};

pub(super) const HOME: &str = "https://github.com/ahau1928/video-downloader";
const API: &str = "https://api.github.com/repos/ahau1928/video-downloader/releases/latest";
const FULL: &str = "windows-x86_64";
const LIGHT: &str = "windows-x86_64-light";
const UNAVAILABLE: &str = "无法连接 GitHub，请检查网络或代理后重试。";
const INVALID: &str = "发布信息不完整，请稍后重试或查看 GitHub 发布页。";
const LIMIT: usize = 512 * 1024;

fn stable(raw: &str) -> Result<Version, String> {
    let value = Version::parse(raw.trim().strip_prefix('v').unwrap_or(raw.trim())).map_err(|_| INVALID)?;
    if !value.pre.is_empty() || !value.build.is_empty() { return Err(INVALID.into()); }
    Ok(value)
}

fn newer(raw: &str) -> Result<bool, String> {
    Ok(stable(raw)? > stable(env!("CARGO_PKG_VERSION"))?)
}

fn client(app: &AppHandle, url: &str, redirects: Policy) -> Result<Client, String> {
    let mut builder = Client::builder()
        .user_agent(concat!("video-downloader/", env!("CARGO_PKG_VERSION")))
        .https_only(true).timeout(Duration::from_secs(16))
        .connect_timeout(Duration::from_secs(8)).no_proxy().redirect(redirects);
    if let Some(route) = network::current_route(app, url)? {
        builder = builder.proxy(reqwest::Proxy::all(route).map_err(|_| "更新代理配置无效")?);
    }
    builder.build().map_err(|_| UNAVAILABLE.to_string())
}

async fn json(app: &AppHandle, url: &str) -> Result<Value, String> {
    let mut response = client(app, url, Policy::limited(5))?.get(url).send().await.map_err(|_| UNAVAILABLE)?;
    if !response.status().is_success() { return Err(UNAVAILABLE.into()); }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| UNAVAILABLE)? {
        if bytes.len() + chunk.len() > LIMIT { return Err(INVALID.into()); }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| INVALID.to_string())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Release {
    pub version: String,
    pub date: String,
    pub manifest: Option<Value>,
}

fn metadata(doc: &Value) -> Result<Release, String> {
    if doc["draft"] != false || doc["prerelease"] != false { return Err(INVALID.into()); }
    let version = stable(doc["tag_name"].as_str().ok_or(INVALID)?)?.to_string();
    Ok(Release { version, date: doc["published_at"].as_str().unwrap_or("").into(), manifest: None })
}

fn redirected_release(location: &str) -> Result<Release, String> {
    let tag = location.strip_prefix(&format!("{HOME}/releases/tag/")).ok_or(INVALID)?;
    Ok(Release { version: stable(tag)?.to_string(), date:String::new(), manifest:None })
}

async fn latest_tag(app: &AppHandle) -> Result<Release, String> {
    // The public Latest redirect also works for pre-updater versions and
    // doesn't consume the shared GitHub API quota. Never visit a supplied URL.
    let url = format!("{HOME}/releases/latest");
    let response = client(app, &url, Policy::none())?.head(&url).send().await.map_err(|_| UNAVAILABLE)?;
    if !response.status().is_redirection() { return Err(UNAVAILABLE.into()); }
    let location = response.headers().get(reqwest::header::LOCATION)
        .and_then(|v|v.to_str().ok()).ok_or(INVALID)?;
    redirected_release(location)
}

pub(super) async fn check(app: &AppHandle) -> Result<Release, String> {
    let mut result = match latest_tag(app).await {
        Ok(release) => release,
        Err(_) => match json(app, API).await {
          Ok(doc) => metadata(&doc)?,
          Err(_) => {
            let doc = json(app, &format!("{HOME}/releases/latest/download/latest.json")).await?;
            let version = stable(doc["version"].as_str().ok_or(INVALID)?)?.to_string();
            Release { version, date: doc["pub_date"].as_str().unwrap_or("").into(), manifest: Some(doc) }
          }
        }
    };
    if newer(&result.version)? {
        if result.manifest.is_none() {
            result.manifest = Some(json(app, &format!("{HOME}/releases/download/v{}/latest.json", result.version)).await
                .map_err(|_| INVALID)?);
        }
        result.asset(false)?;
        if result.date.is_empty() {
            result.date = result.manifest.as_ref().and_then(|m| m["pub_date"].as_str()).unwrap_or("").into();
        }
    } else {
        result.manifest = None;
    }
    Ok(result)
}

fn installed_here() -> Option<bool> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    let root = RegKey::predef(HKEY_CURRENT_USER);
    let key = root.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\视频下载器").ok()?;
    for (key_name, expected) in [
        ("DisplayName", "视频下载器"), ("Publisher", "jasonpan"),
        ("MainBinaryName", "lumen-video-downloader.exe"), ("DisplayVersion", env!("CARGO_PKG_VERSION"))
    ] {
        if key.get_value::<String,_>(key_name).ok()? != expected { return Some(false); }
    }
    let base = key.get_value::<String,_>("InstallLocation").ok()?;
    let dir = Path::new(base.trim_matches('"'));
    let saved = root.open_subkey(r"Software\jasonpan\视频下载器").ok()?.get_value::<String,_>("").ok()?;
    if Path::new(saved.trim_matches('"')) != dir { return Some(false); }
    let exe = dir.join("lumen-video-downloader.exe");
    Some(exe.canonicalize().ok()? == std::env::current_exe().ok()?.canonicalize().ok()?)
}

impl Release {
    pub fn available(&self) -> bool { newer(&self.version).unwrap_or(false) && self.asset(false).is_ok() }

    pub fn notes(&self) -> String {
        self.manifest.as_ref().and_then(|v| v["notes"].as_str()).unwrap_or("").chars().take(4000).collect()
    }

    fn asset(&self, light: bool) -> Result<(&'static str, &Value), String> {
        let doc = self.manifest.as_ref().ok_or(INVALID)?;
        if stable(&self.version)?.to_string() != self.version || doc["version"] != self.version {
            return Err(INVALID.into());
        }
        let (target, suffix) = if light { (LIGHT, "upgrade") } else { (FULL, "setup") };
        let item = &doc["platforms"][target];
        let url = format!("{HOME}/releases/download/v{0}/video-downloader_{0}_x64-{suffix}.exe", self.version);
        if item["url"] != url || !item["signature"].as_str().is_some_and(|s| (80..=4096).contains(&s.len())) {
            return Err(INVALID.into());
        }
        Ok((target, item))
    }

    pub fn size(&self, light: bool) -> u64 {
        self.asset(light).ok().and_then(|(_, v)| v["size"].as_u64()).unwrap_or_default()
    }

    pub fn can_use_light(&self, app: &AppHandle) -> bool {
        if self.asset(true).is_err() || installed_here() != Some(true) { return false; }
        let queue = app.state::<queue::Queue>();
        let _guard = queue.tools.read().unwrap();
        updater::bundled_ready(app)
    }

    pub fn prepare(&self, app: &AppHandle, light: bool) -> Result<Update, String> {
        let (target, item) = self.asset(light)?;
        let url = item["url"].as_str().ok_or(INVALID)?;
        let mut builder = app.updater_builder().target(target).restart_after_install(true)
            .configure_client(|c| c.https_only(true).connect_timeout(Duration::from_secs(12)));
        builder = if let Some(proxy) = network::current_route(app, url)? {
            builder.proxy(tauri::Url::parse(&proxy).map_err(|_| "更新代理配置无效")?)
        } else { builder.no_proxy() };
        let mut update = builder.build().map_err(|_| INVALID)?
            .restore_update(self.manifest.clone().ok_or(INVALID)?).map_err(|_| INVALID)?
            .ok_or("当前版本无需升级。")?;
        if update.download_url.as_str() != url || update.version != self.version { return Err(INVALID.into()); }
        update.timeout = Some(Duration::from_secs(900));
        Ok(update)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn latest_redirect_is_scoped_to_stable_project_tags() {
        let base = format!("{HOME}/releases/tag/");
        assert_eq!(redirected_release(&format!("{base}v0.6.8")).unwrap().version,"0.6.8");
        for bad in ["v0.6.9-beta", "v1.0.1?next=abc", "../v0.6.10", "v1.0.0/extra"] {
            assert!(redirected_release(&format!("{base}{bad}")).is_err());
        }
        assert!(redirected_release("https://example.org/releases/tag/v0.6.12").is_err());
    }
    #[test]
    fn stable_versions_and_legacy_release() {
        let old = json!({"tag_name":"v0.6.8","draft":false,"prerelease":false});
        assert!(!metadata(&old).unwrap().available());
        assert!(stable("v0.6.10").unwrap() > stable("v0.6.9").unwrap());
        assert!(!newer(env!("CARGO_PKG_VERSION")).unwrap());
        assert!(stable("1.1.0-rc.1").is_err());
        assert!(stable("1.2.3+test").is_err());
        for key in ["draft","prerelease"] {
            let mut doc = old.clone();
            doc[key] = true.into();
            assert!(metadata(&doc).is_err());
        }
    }
    #[test]
    fn exact_assets_and_mandatory_full_fallback() {
        let version = "99.1.2";
        let mut release = Release { version: version.into(), date:String::new(), manifest: Some(json!({
            "version":version, "platforms": { (FULL): {
                "url":format!("{HOME}/releases/download/v{0}/video-downloader_{0}_x64-setup.exe",version),
                "signature":"a".repeat(160)
            }}
        }))};
        assert!(release.available());
        assert!(release.asset(true).is_err());
        let mut tampered = release.clone();
        tampered.manifest.as_mut().unwrap()["version"] = "0.1.0".into();
        assert!(!tampered.available());
        release.manifest.as_mut().unwrap()["platforms"][FULL]["url"] = "https://example.org/a.exe".into();
        assert!(!release.available());
    }
}
