//! Resolve one route per operation. Only read the current user's Windows settings.
use crate::*;
use tauri::Url;
use windows_sys::Win32::{Foundation::GlobalFree, Networking::WinHttp::*};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    System,
    Direct,
    Manual,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(from = "StoredProxy")]
pub struct ProxySettings {
    pub proxy_mode: Mode,
    pub proxy: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct StoredProxy {
    proxy_mode: Option<Mode>,
    use_proxy: Option<bool>,
    proxy: Option<String>,
}

impl From<StoredProxy> for ProxySettings {
    fn from(old: StoredProxy) -> Self {
        let proxy = old.proxy.unwrap_or_default().trim().to_string();
        let proxy_mode = old.proxy_mode.unwrap_or_else(|| match (old.use_proxy, proxy.as_str()) {
            (Some(false), _) => Mode::Direct,
            (_, "http://127.0.0.1:7897" | "") => Mode::System,
            _ => Mode::Manual,
        });
        Self { proxy_mode, proxy }
    }
}

impl ProxySettings {
    pub fn validate(&self) -> Result<(), String> {
        if self.proxy_mode == Mode::Manual {
            endpoint(&self.proxy)?;
        }
        Ok(())
    }

    pub fn resolve(&self, url: &str) -> Result<Option<String>, String> {
        match self.proxy_mode {
            Mode::Direct => Ok(None),
            Mode::Manual => endpoint(&self.proxy).map(Some),
            Mode::System => {
                let target = Url::parse(url).map_err(|_| "无法识别目标网址")?;
                if is_loopback(&target) { return Ok(None); }
                system_config()?.route(&target)
            }
        }
    }
}

pub fn current_route(app: &AppHandle, url: &str) -> Result<Option<String>, String> {
    let config = app.state::<queue::Queue>().data.lock().unwrap().settings.network.clone();
    config.resolve(url)
}

fn endpoint(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    let invalid = "代理地址无效，请填写主机和端口，例如 http://127.0.0.1:7890";
    if raw.is_empty() || raw.contains(char::is_whitespace) || raw.contains(['\\', '@', ';']) {
        return Err(invalid.into());
    }
    let address = if raw.contains("://") { raw.to_string() } else { format!("http://{raw}") };
    let parsed = Url::parse(&address).map_err(|_| invalid)?;
    if !matches!(parsed.scheme(), "http" | "https" | "socks4" | "socks5" | "socks5h")
        || parsed.host_str().is_none()
        || !matches!(parsed.path(), "" | "/")
        || parsed.query().is_some() || parsed.fragment().is_some()
        || parsed.port_or_known_default().unwrap_or(0) == 0
        || !address.trim_end_matches('/').rsplit_once(':').is_some_and(|(_,p)| p.parse::<u16>().is_ok())
    {
        return Err(invalid.into());
    }
    Ok(address.trim_end_matches('/').to_string())
}

fn is_loopback(target: &Url) -> bool {
    let host = target.host_str().unwrap_or_default().trim_matches(['[', ']']);
    host == "localhost" || host.ends_with(".localhost")
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

#[derive(Default)]
struct Config {
    servers: String,
    bypass: String,
    script: String,
}

impl Config {
    fn server(&self, protocol: &str) -> Result<Option<String>, String> {
        let mut default = None;
        let mut socks = None;
        for entry in self.servers.split([';', ' ']).filter(|s|!s.is_empty()) {
            match entry.split_once('=') {
                Some((key, value)) if key.eq_ignore_ascii_case(protocol) => return endpoint(value).map(Some),
                Some((key, value)) if key.eq_ignore_ascii_case("socks") => {
                    socks = Some(if value.contains("://") { value.to_string() } else { format!("socks5://{value}") });
                }
                None if default.is_none() => default = Some(entry),
                _ => {}
            }
        }
        default.or(socks.as_deref()).map(endpoint).transpose()
    }

    fn route(&self, url: &Url) -> Result<Option<String>, String> {
        if !self.script.is_empty() {
            match pac_route(&self.script, url) {
                Ok(route) => return Ok(route),
                Err(e) if self.servers.is_empty() => return Err(e),
                Err(_) => {}
            }
        }
        if bypasses(&self.bypass, url) { return Ok(None); }
        self.server(url.scheme())
    }
}

fn bypasses(list: &str, url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let with_port = format!("{}:{}", host, url.port_or_known_default().unwrap_or_default());
    list.split([';', ',', ' ']).filter(|s| !s.is_empty()).any(|s| {
        let rule = s.to_ascii_lowercase();
        let rule = match rule.split_once("://") {
            Some((scheme, rule)) if scheme == url.scheme() => rule,
            Some(_) => return false,
            None => &rule,
        };
        if rule == "<local>" { return !host.contains(['.', ':']); }
        let value = if rule.contains(':') && !rule.ends_with(']') { &with_port } else { &host };
        let mut parts = rule.split('*');
        let Some(mut rest) = value.strip_prefix(parts.next().unwrap()) else { return false };
        let Some(last) = parts.next_back() else { return rest.is_empty() };
        for part in parts {
            let Some((_, tail)) = rest.split_once(part) else { return false };
            rest = tail;
        }
        rest.ends_with(last)
    })
}

// WinHTTP allocates these null-terminated strings with GlobalAlloc.
unsafe fn take_string(ptr: *mut u16) -> String {
    if ptr.is_null() { return String::new(); }
    let mut len = 0;
    while *ptr.add(len) != 0 { len += 1; }
    let value = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
    GlobalFree(ptr.cast());
    value
}

fn system_config() -> Result<Config, String> {
    let mut config = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
    unsafe {
        if WinHttpGetIEProxyConfigForCurrentUser(&mut config) == 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::NotFound { return Ok(Config::default()); }
            return Err(format!("读取 Windows 代理失败，请在网络设置中选择直连或手动代理。{error}"));
        }
        Ok(Config {
            servers: take_string(config.lpszProxy),
            bypass: take_string(config.lpszProxyBypass),
            script: take_string(config.lpszAutoConfigUrl),
        })
    }
}

// Only resolve an explicitly configured PAC, off the UI thread and without automatic logon.
fn pac_route(script: &str, target: &Url) -> Result<Option<String>, String> {
    let error = "无法读取 Windows 自动代理脚本，请检查网络或改用手动代理。";
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
    let script = wide(script);
    let target_wide = wide(target.as_str());
    let mut options = WINHTTP_AUTOPROXY_OPTIONS {
        dwFlags: WINHTTP_AUTOPROXY_CONFIG_URL,
        lpszAutoConfigUrl: script.as_ptr(),
        ..Default::default()
    };
    let mut info = WINHTTP_PROXY_INFO::default();
    unsafe {
        let session = WinHttpOpen(wide("VideoDownloader").as_ptr(), WINHTTP_ACCESS_TYPE_NO_PROXY,
            std::ptr::null(), std::ptr::null(), 0);
        if session.is_null() { return Err(error.into()); }
        WinHttpSetTimeouts(session, 3000, 3000, 3000, 5000);
        let ok = WinHttpGetProxyForUrl(session, target_wide.as_ptr(), &mut options, &mut info);
        WinHttpCloseHandle(session);
        if ok == 0 { return Err(error.into()); }
        let config = Config {
            servers: take_string(info.lpszProxy),
            bypass: take_string(info.lpszProxyBypass),
            script: String::new(),
        };
        if info.dwAccessType == WINHTTP_ACCESS_TYPE_NO_PROXY { return Ok(None); }
        config.route(target)
    }
}

#[derive(Serialize)]
pub struct SystemProxyStatus {
    http: Option<String>,
    https: Option<String>,
    pac: bool,
}

#[tauri::command]
pub async fn system_proxy_status() -> Result<SystemProxyStatus, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let config = system_config()?;
        Ok(SystemProxyStatus {
            http: config.server("http")?,
            https: config.server("https")?,
            pac: !config.script.is_empty(),
        })
    }).await.map_err(|e|e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_legacy_and_preserves_explicit_modes() {
        for (json, expected) in [
            (serde_json::json!({}), Mode::System),
            (serde_json::json!({"use_proxy":true,"proxy":"http://127.0.0.1:7897"}), Mode::System),
            (serde_json::json!({"use_proxy":false,"proxy":"http://127.0.0.1:7897"}), Mode::Direct),
            (serde_json::json!({"use_proxy":true,"proxy":"localhost:8888"}), Mode::Manual),
            (serde_json::json!({"proxy_mode":"manual","proxy":"http://127.0.0.1:7897"}), Mode::Manual),
        ] {
            let settings: queue::Settings = serde_json::from_value(json).unwrap();
            assert_eq!(settings.network.proxy_mode, expected);
            let saved = serde_json::to_value(settings).unwrap();
            assert!(saved.get("use_proxy").is_none());
            let restored: queue::Settings = serde_json::from_value(saved).unwrap();
            assert_eq!(restored.network.proxy_mode, expected);
        }
    }

    #[test]
    fn handles_protocol_specific_and_shared_windows_proxies() {
        let config = Config { servers: "http=cache:8080;https=127.0.0.1:7892".into(), ..Default::default() };
        assert_eq!(config.server("https").unwrap().as_deref(), Some("http://127.0.0.1:7892"));
        assert_eq!(config.server("http").unwrap().as_deref(), Some("http://cache:8080"));
        let common = Config { servers: "127.0.0.1:1080".into(), ..Default::default() };
        assert_eq!(common.server("http").unwrap(), common.server("https").unwrap());
        assert_eq!(Config::default().server("https").unwrap(), None);
    }

    #[test]
    fn bypass_rules_match_only_the_intended_hosts() {
        let rules = "<local>;*.internal;10.*;https://host.test:443;*foo*.example.net";
        for host in ["printer", "a.internal", "10.2.3.4", "host.test", "afoo1.example.net"] {
            assert!(bypasses(rules, &Url::parse(&format!("https://{host}/")).unwrap()));
        }
        for url in ["https://a.internal.other/", "http://host.test/", "https://host.test:8443/", "https://foo.example.org/"] {
            assert!(!bypasses(rules, &Url::parse(url).unwrap()));
        }
        for url in ["http://localhost/", "http://127.0.0.2:9000", "http://[::1]"] {
            assert_eq!(ProxySettings::default().resolve(url).unwrap(), None);
        }
    }

    #[test]
    fn manual_validation_and_direct_override() {
        for bad in ["", "bad", "http://user:pass@host:88", "https://foo:99999", "host:0", "file:///tmp", "http://host:80/path"] {
            assert!(endpoint(bad).is_err(), "{bad}");
        }
        assert_eq!(endpoint(" [::1]:1080 ").unwrap(), "http://[::1]:1080");
        assert_eq!(endpoint("socks5://localhost:1080").unwrap(), "socks5://localhost:1080");
        let manual = ProxySettings { proxy_mode: Mode::Manual, proxy: "localhost:7897".into() };
        assert_eq!(manual.resolve("https://example.org").unwrap().as_deref(), Some("http://localhost:7897"));
        let direct = ProxySettings { proxy_mode: Mode::Direct, ..manual };
        assert!(direct.resolve("https://example.org").unwrap().is_none());
    }
}
