//! Interactive parsing has a fast first response and optional follow-up details.
use crate::*;
use std::sync::{OnceLock, atomic::{AtomicBool, Ordering}};
struct Pending { id: u64, flag: Arc<AtomicBool>, data: Option<(ProbeResult, Value, Option<String>)> }
static CURRENT: OnceLock<Mutex<Option<Pending>>> = OnceLock::new();
fn current()-> &'static Mutex<Option<Pending>> { CURRENT.get_or_init(||Mutex::new(None)) }
pub fn begin(id:u64)->Arc<AtomicBool> {
    let flag=Arc::new(AtomicBool::new(false));let mut state=current().lock().unwrap();
    if let Some(old)=state.as_ref(){old.flag.store(true,Ordering::Relaxed);}
    *state=Some(Pending{id,flag:flag.clone(),data:None});flag
}
pub fn save(id:u64,data:(ProbeResult,Value,Option<String>)) {
    if let Some(state)=current().lock().unwrap().as_mut().filter(|p|p.id==id && !p.flag.load(Ordering::Relaxed)){state.data=Some(data)}
}
#[tauri::command]
pub fn cancel_preview(id:u64) {
    if let Some(state)=current().lock().unwrap().as_mut().filter(|p|p.id==id){state.flag.store(true,Ordering::Relaxed);state.data=None;}
}
#[tauri::command]
pub async fn preview_details(app:AppHandle,id:u64)->Result<ProbeResult,String> {
    let (flag,(mut result,json,proxy))={
        let mut state=current().lock().unwrap();let p=state.as_mut().filter(|p|p.id==id).ok_or("解析已过期")?;
        (p.flag.clone(),p.data.take().ok_or("没有待补充的信息")?)
    };
    tauri::async_runtime::spawn_blocking(move||{
        process::set_cancel(Some(flag.clone()));
        let q=app.state::<queue::Queue>();let _guard=q.tools.read().unwrap();
        // Run independent optional requests in parallel, with the same cancellation flag.
        let thumbnail=result.thumbnail.clone();let referer=result.webpage_url.clone();
        let thumb_flag=flag.clone();let thumb_proxy=proxy.clone();let thumb_app=app.clone();
        let thumb=thread::spawn(move||{process::set_cancel(Some(thumb_flag));
            let data=thumbnail.as_deref().and_then(|url|fetch_thumbnail_data_url_proxy(&thumb_app,url,&referer,thumb_proxy.as_deref()));
            process::set_cancel(None);data});
        if result.extractor.to_ascii_lowercase().contains("vimeo") {
            audio_probe::enrich(&app,&json,&mut result.formats,proxy.as_deref());
        }
        if let Ok(Some(data))=thumb.join(){result.thumbnail=Some(data)}
        process::set_cancel(None);
        if flag.load(Ordering::Relaxed){Err("解析已过期".into())}else{Ok(result)}
    }).await.map_err(|e|e.to_string())?
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn replacing_preview_cancels_only_previous_request(){
        let first=begin(100);let next=begin(101);assert!(first.load(Ordering::Relaxed));
        cancel_preview(100);assert!(!next.load(Ordering::Relaxed));cancel_preview(101);assert!(next.load(Ordering::Relaxed));
    }
}
