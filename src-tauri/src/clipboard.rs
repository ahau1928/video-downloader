use windows_sys::Win32::System::{DataExchange::*, Memory::*};

// Read Unicode text only on a paste gesture. Never poll or modify the clipboard.
pub fn read_text() -> Result<String, String> {
    const CF_UNICODETEXT: u32 = 13;
    for _ in 0..5 {
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                let data = GetClipboardData(CF_UNICODETEXT);
                let result = if data.is_null() {
                    Err("剪贴板中没有文字，请先复制链接。".into())
                } else {
                    let units = GlobalSize(data) / 2;
                    let ptr = GlobalLock(data).cast::<u16>();
                    if ptr.is_null() {
                        Err("无法读取剪贴板，请尝试 Ctrl + V。".into())
                    } else {
                        let text = std::slice::from_raw_parts(ptr, units.min(2_000_002));
                        let result = match text.iter().position(|u| *u == 0) {
                            Some(end) => Ok(String::from_utf16_lossy(&text[..end]).trim().to_owned()),
                            None => Err("剪贴板内容过长，请分批粘贴。".into()),
                        };
                        GlobalUnlock(data);
                        result
                    }
                };
                CloseClipboard();
                return result;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    Err("剪贴板正被占用，请尝试 Ctrl + V。".into())
}
