//! Debug-only end-to-end checks. Never included in release installers.
use crate::*;
use std::{io::{Read,Write},time::{Duration,Instant}};
pub fn preview_test(app:&AppHandle)->bool{
    let Some(dir)=std::env::var_os("VIDEOTOOL_PREVIEW_TEST") else{return false};
    app.manage(queue::Queue{data:Mutex::new(queue::Snapshot::default()),running:Mutex::new(Default::default()),transcode:Mutex::new(()),tools:std::sync::RwLock::new(()),store:PathBuf::from(&dir).join("queue.json"),closing:std::sync::atomic::AtomicBool::new(false)});
    let app=app.clone();for w in app.webview_windows().values(){let _=w.hide();}
    thread::spawn(move||{
        let dir=PathBuf::from(dir);let _=fs::create_dir_all(&dir);let mut reports=Vec::new();
        let local=std::env::var_os("VIDEOTOOL_PREVIEW_LOCAL").is_some();
        let requests=Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let urls=if local{
            let bytes=fs::read(dir.join("fixture.mp4")).unwrap();let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let port=listener.local_addr().unwrap().port();let hits=requests.clone();
            thread::spawn(move||for stream in listener.incoming(){let Ok(mut stream)=stream else{break};let bytes=bytes.clone();let hits=hits.clone();thread::spawn(move||{
                let mut buf=[0;4096];let n=stream.read(&mut buf).unwrap_or(0);let request=String::from_utf8_lossy(&buf[..n]);let path=request.split_whitespace().nth(1).unwrap_or("");
                let (kind,body)=if path=="/slow.jpg"{hits.fetch_add(1,std::sync::atomic::Ordering::Relaxed);thread::sleep(Duration::from_secs(3));("image/jpeg",vec![0xff,0xd8,0xff,0xd9])}else if path=="/video.mp4"{("video/mp4",bytes)}else{("text/html",format!("<html><head><title>Preview timing</title><meta property=\"og:image\" content=\"http://127.0.0.1:{port}/slow.jpg\"></head><body><video poster=\"http://127.0.0.1:{port}/slow.jpg\" controls src=\"http://127.0.0.1:{port}/video.mp4\"></video></body></html>").into_bytes())};
                let _=stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).as_bytes());if !request.starts_with("HEAD "){let _=stream.write_all(&body);}
            });});vec![format!("http://127.0.0.1:{port}/page.html")]
        }else{vec!["https://www.youtube.com/watch?v=vUYq38wC_xI".into(),"https://vimeo.com/1225261153".into(),"https://www.bilibili.com/video/BV1z5Gd6WEST/".into()]};
        for (i,url) in urls.iter().enumerate(){
            let id=1000+i as u64;let started=Instant::now();
            let result=tauri::async_runtime::block_on(probe_video(app.clone(),ProbeRequest{retry_revision:None,retry:false,full:false,preview_id:Some(id),url:url.into(),network:network::ProxySettings::default(),cookies_browser:None,cookies_file:None}));
            let first=started.elapsed().as_millis();
            match result{
                Ok(metadata)=>{let before=metadata.formats.len();let before_hits=requests.load(std::sync::atomic::Ordering::Relaxed);let details=tauri::async_runtime::block_on(preview::preview_details(app.clone(),id));
                    reports.push(match details{Ok(d)=>serde_json::json!({"url":url,"passed":before==d.formats.len()&&(!local||(before_hits==0&&requests.load(std::sync::atomic::Ordering::Relaxed)==1&&d.thumbnail.as_ref().is_some_and(|s|s.starts_with("data:")))),"first_result_ms":first,"total_ms":started.elapsed().as_millis(),"thumbnail_requests_before_result":before_hits,"formats":before,"audio":select_download_formats(&d,None,None,None,&SaveStrategy::Auto).audio}),Err(_)=>serde_json::json!({"url":url,"passed":false,"first_result_ms":first,"details_failed":true})});},
                Err(e)=>reports.push(serde_json::json!({"url":url,"passed":false,"first_result_ms":first,"parse_failed":true,
                    "reason": if e.contains("登录") { "login" } else if e.contains("数据无法解析") { "json" } else { "other" }}))
            }
        }
        let _=atomic_json(&dir.join("preview-test.json"),&reports);app.exit(0);
    });true
}
pub fn subtitle_test(app:&AppHandle)->bool{
    let Some(dir)=std::env::var_os("VIDEOTOOL_SUBTITLE_TEST") else{return false};
    app.manage(queue::Queue{data:Mutex::new(queue::Snapshot::default()),running:Mutex::new(Default::default()),transcode:Mutex::new(()),tools:std::sync::RwLock::new(()),store:PathBuf::from(&dir).join("queue.json"),closing:std::sync::atomic::AtomicBool::new(false)});
    let app=app.clone();for w in app.webview_windows().values(){let _=w.hide();}
    thread::spawn(move||{
        let dir=PathBuf::from(dir);let _=fs::create_dir_all(&dir);
        let mut settings=queue::Settings::default();settings.output_dir=dir.to_string_lossy().into();settings.subtitles.enabled=true;
        settings.subtitles.language=std::env::var("VIDEOTOOL_SUBTITLE_LANGUAGE").unwrap_or("bilingual".into());
        settings.subtitles.source=std::env::var("VIDEOTOOL_SUBTITLE_SOURCE").unwrap_or("prefer".into());
        let url=std::env::var("VIDEOTOOL_SUBTITLE_URL").unwrap_or("https://www.youtube.com/watch?v=jNQXAC9IVRw".into());
        let result=crate::subtitles::download(&app,&url,&settings,None,None);
        let report=match &result{Ok(r)=>serde_json::json!({"passed":true,"output":r}),Err(e)=>serde_json::json!({"passed":false,"error":e})};
        let _=atomic_json(&dir.join("subtitle-test-result.json"),&report);app.exit(if result.is_ok(){0}else{1});
    });true
}
pub fn vimeo_probe(app:&AppHandle)->bool{
    let Some(dir)=std::env::var_os("VIDEOTOOL_VIMEO_PROBE") else{return false};
    let app=app.clone();for w in app.webview_windows().values(){let _=w.hide();}
    thread::spawn(move||{let dir=PathBuf::from(dir);let _=fs::create_dir_all(&dir);
        let youtube=std::env::var_os("VIDEOTOOL_AUDIO_PROBE").is_some();
        let ids=if youtube{vec!["9vnr69Lg4_I","vUYq38wC_xI"]}else{vec!["1225262877","1225264445","1225261153"]};
        for id in ids{let result=(||->Result<Value,String>{
            let url=if youtube{format!("https://www.youtube.com/watch?v={id}")}else{format!("https://vimeo.com/{id}")};let mut args:Vec<OsString>=vec!["-J".into(),"--skip-download".into(),"--proxy".into(),"http://127.0.0.1:7897".into()];
            let _lease=push_cookies_args(&app,&mut args,&url,None,None)?;args.extend(["--".into(),url.into()]);
            let output=process::run(&resolve_tool(&app,"yt-dlp"),yt_args(&app,args),Duration::from_secs(180),|_|{})?;
            let data:Value=serde_json::from_str(&output.stdout).map_err(|e|e.to_string())?;
            let formats:Vec<Value>=data["formats"].as_array().ok_or("No formats")?.iter().map(|f|{let mut out=serde_json::Map::new();for key in ["format_id","ext","vcodec","acodec","height","width","abr","tbr","audio_channels","protocol","format_note","language","language_preference"]{out.insert(key.into(),f[key].clone());}Value::Object(out)}).collect();
            Ok(serde_json::json!({"id":id,"title":data["title"],"formats":formats,"selected":data["format_id"],"version":data["_version"]}))
        })();let report=match result{Ok(v)=>v,Err(e)=>serde_json::json!({"error":e})};let _=atomic_json(&dir.join(format!("{id}.json")),&report);}
        app.exit(0);
    });true
}
pub fn vimeo_download(app:&AppHandle)->bool{
    let Some(dir)=std::env::var_os("VIDEOTOOL_VIMEO_DOWNLOAD") else{return false};
    let app=app.clone();for w in app.webview_windows().values(){let _=w.hide();}
    thread::spawn(move||{let dir=PathBuf::from(dir);let _=fs::create_dir_all(&dir);
        let result=(||->Result<Vec<Value>,String>{
            // Reuse only Vimeo's existing grant through the normal lease, before isolating test storage.
            let lease=browser_auth::lease("https://vimeo.com/1225262877")?;
            let cookie_file=lease.as_ref().map(|l|l.0.to_string_lossy().to_string());
            std::env::set_var("VIDEOTOOL_TEST_DIR",&dir);queue::init(&app);
            let outputs=dir.join("outputs");fs::create_dir_all(&outputs).map_err(|e|e.to_string())?;
            let mut reports=Vec::new();
            for id in ["1225262877","1225264445","1225261153"]{
                let url=format!("https://vimeo.com/{id}");
                let metadata=probe_metadata(&app,&url,Some("http://127.0.0.1:7897"),None,cookie_file.as_deref())?;
                let selection=select_download_formats(&metadata,None,None,None,&SaveStrategy::Auto);
                ensure(selection.audio.is_some(),"Vimeo audio rendition was discarded")?;
                let selector=selection.format_selector.clone();
                let enriched_audio=serde_json::to_value(selection.audio).map_err(|e|e.to_string())?;
                ensure(selection.audio.is_some_and(|a|a.acodec.as_deref()==Some("aac") && a.abr.is_some() && a.filesize_approx.is_some()),"Audio enrichment did not provide AAC and estimated bitrate/size")?;
                let downloaded=engine::download(app.clone(),DownloadRequest{filename_codecs:false,filename_suffix:false,conflict_action:"number".into(),audio_only:false,url,output_dir:outputs.to_string_lossy().into(),proxy:Some("http://127.0.0.1:7897".into()),cookies_browser:None,cookies_file:cookie_file.clone(),quality_height:None,video_format_id:None,audio_format_id:None,save_strategy:SaveStrategy::Auto,metadata:Some(metadata)})?;
                let media=crate::transcode::probe(&app,Path::new(&downloaded.output_path),false)?;
                ensure(media.audio_index.is_some(),"Downloaded Vimeo video has no audio")?;
                let levels=process::run(&resolve_tool(&app,"ffmpeg"),vec!["-hide_banner".into(),"-i".into(),downloaded.output_path.clone().into(),"-vn".into(),"-af".into(),"volumedetect".into(),"-f".into(),"null".into(),"NUL".into()],Duration::from_secs(120),|_|{})?;
                let maximum=levels.stderr.lines().find(|s|s.contains("max_volume:")).ok_or("Unable to verify audio signal")?.split("max_volume:").last().unwrap_or("").trim().to_string();
                ensure(!maximum.contains("-inf"),"Audio stream is entirely silent")?;
                reports.push(serde_json::json!({"id":id,"parsed_audio":enriched_audio,"selector":selector,"width":media.width,"height":media.height,"duration":media.duration,"video_codec":media.codec,"audio_codec":media.audio_codec,"max_volume":maximum,"bytes":media.size,"container":downloaded.container,"output":downloaded.output_path}));
            }Ok(reports)
        })();let passed=result.is_ok();let report=match result{Ok(checks)=>serde_json::json!({"passed":true,"videos":checks}),Err(e)=>serde_json::json!({"passed":false,"error":e})};let _=atomic_json(&dir.join("vimeo-test-result.json"),&report);app.exit(if passed{0}else{1});
    });true
}
pub fn start(app:&AppHandle)->bool{if std::env::var_os("VIDEOTOOL_SELF_TEST").is_none(){return false}let app=app.clone();for window in app.webview_windows().values(){let _=window.hide();}thread::spawn(move||{let result=run(&app);let report=match &result{Ok(checks)=>serde_json::json!({"passed":true,"checks":checks}),Err(e)=>serde_json::json!({"passed":false,"error":e})};let _=atomic_json(&app_data_dir(&app).join("self-test-result.json"),&report);app.exit(if result.is_ok(){0}else{1});});true}
fn ensure(value:bool,message:&str)->Result<(),String>{if value{Ok(())}else{Err(message.into())}}
fn run(app:&AppHandle)->Result<Vec<String>,String>{
    let dir=app_data_dir(app);fs::create_dir_all(&dir).map_err(|e|e.to_string())?;let output_dir=dir.join("outputs");fs::create_dir_all(&output_dir).map_err(|e|e.to_string())?;
    {let q=app.state::<queue::Queue>();let mut state=q.data.lock().unwrap();state.settings.auto_update=false;state.settings.network.proxy_mode=network::Mode::Direct;state.settings.output_dir=output_dir.to_string_lossy().into();}
    let mut checks=Vec::new();let fixture=dir.join("fixture.mp4");
    process::run(&resolve_tool(app,"ffmpeg"),vec!["-y".into(),"-f".into(),"lavfi".into(),"-i".into(),"testsrc=size=160x90:rate=15".into(),"-f".into(),"lavfi".into(),"-i".into(),"sine=frequency=440:sample_rate=44100".into(),"-t".into(),"2".into(),"-c:v".into(),"libx264".into(),"-pix_fmt".into(),"yuv420p".into(),"-c:a".into(),"aac".into(),fixture.as_os_str().into()],Duration::from_secs(30),|_|{})?;
    let original=fs::read(&fixture).map_err(|e|e.to_string())?;
    let first=engine::transcode(app.clone(),TranscodeRequest{options:None,input_path:fixture.to_string_lossy().into(),output_path:None,quality_mode:Some("balanced".into()),delete_source:Some(false)})?;
    let second=engine::transcode(app.clone(),TranscodeRequest{options:None,input_path:fixture.to_string_lossy().into(),output_path:None,quality_mode:Some("size".into()),delete_source:Some(false)})?;
    ensure(first.output_path!=second.output_path,"同名转码结果未避让")?;ensure(fs::read(&fixture).map_err(|e|e.to_string())?==original,"源文件被修改")?;checks.push("MP4 源目录转码、同名自动避让、源文件保持原样".into());
    let fail=engine::transcode(app.clone(),TranscodeRequest{options:None,input_path:fixture.to_string_lossy().into(),output_path:Some(fixture.to_string_lossy().into()),quality_mode:None,delete_source:Some(true)});
    ensure(fail.is_err()&&fixture.exists(),"输入输出相同未拒绝")?;checks.push("拒绝输入输出相同，失败不删除源文件".into());
    let listener=std::net::TcpListener::bind("127.0.0.1:0").map_err(|e|e.to_string())?;let port=listener.local_addr().unwrap().port();thread::spawn(move||{for stream in listener.incoming(){let Ok(mut stream)=stream else{break};let _=stream.set_read_timeout(Some(Duration::from_secs(5)));let mut request=[0;4096];let n=stream.read(&mut request).unwrap_or(0);let head=String::from_utf8_lossy(&request[..n]);let response=format!("HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",original.len());let _=stream.write_all(response.as_bytes());if !head.starts_with("HEAD "){let _=stream.write_all(&original);}}});
    let url=format!("http://127.0.0.1:{port}/sample.mp4");let metadata=probe_metadata(app,&url,None,None,None)?;ensure(!metadata.formats.is_empty(),"直链视频格式为空")?;
    let request=|audio_only|DownloadRequest{filename_codecs:false,filename_suffix:false,conflict_action:String::new(),audio_only,url:url.clone(),output_dir:output_dir.to_string_lossy().into(),proxy:None,cookies_browser:None,cookies_file:None,quality_height:None,video_format_id:None,audio_format_id:None,save_strategy:SaveStrategy::Auto,metadata:Some(metadata.clone())};
    let legacy=output_dir.join(".video-downloader");fs::create_dir_all(&legacy).map_err(|e|e.to_string())?;fs::write(legacy.join("preserve.txt"),b"resume data").map_err(|e|e.to_string())?;
    let downloaded=engine::download(app.clone(),request(false))?;
    ensure(!Path::new(&downloaded.output_path).file_name().unwrap().to_string_lossy().contains('['),"默认文件名仍含身份后缀")?;
    ensure(!legacy.exists(),"旧辅助目录未迁移")?;
    let store=fs::read_dir(dir.join("downloads")).map_err(|e|e.to_string())?.next().unwrap().map_err(|e|e.to_string())?.path();
    ensure(store.join("legacy/preserve.txt").exists(),"迁移丢失旧数据")?;
    ensure(!fs::read_dir(&store).unwrap().flatten().any(|e|e.file_name().to_string_lossy().ends_with("-work")),"成功后未清理工作目录")?;
    checks.push("干净文件名、旧辅助目录无损迁移、完成后临时片段清理".into());ensure(Path::new(&downloaded.output_path).is_file(),"未保存下载文件")?;let repeated=engine::download(app.clone(),request(false))?;ensure(repeated.skipped&&repeated.output_path==downloaded.output_path,"重复身份未匹配")?;
    let duplicate=engine::download(app.clone(),request(true)).unwrap_err();
    ensure(engine::parse_conflict(&duplicate).is_some(),"不同版本重名未提示")?;
    let mut audio_request=request(true);audio_request.conflict_action="suffix".into();
    let audio=engine::download(app.clone(),audio_request)?;ensure(audio.container=="mp3"&&Path::new(&audio.output_path).is_file(),"合一视频提取音频失败")?;checks.push("真实 yt-dlp 直链解析、下载、同格式去重及 MP3 提取".into());
    test_preview_reuse(app, &fixture, &dir)?;
    checks.push("复用解析结果直连媒体、过期地址仅刷新一次、失效后恢复常规下载".into());
    let mut variant=metadata.clone();variant.id="queue-variant".into();
    let before_bytes=fs::read(&downloaded.output_path).map_err(|e|e.to_string())?;
    let variant_settings=app.state::<queue::Queue>().data.lock().unwrap().settings.clone();
    queue::add_tasks(app.clone(),queue::AddRequest{season:None,titles:None,sources:vec![url.clone()],kind:"download".into(),settings:variant_settings,metadata:Some(variant),video_format_id:None,audio_format_id:None,start:true})?;
    let variant_id=queue::queue_snapshot(app.clone()).tasks.last().unwrap().id.clone();
    let before=Instant::now();
    loop {let state=queue::queue_snapshot(app.clone());let task=state.tasks.iter().find(|t|t.id==variant_id).unwrap();if task.status=="awaiting_name"{break}if task.status=="error"||before.elapsed()>Duration::from_secs(20){return Err(format!("重名等待状态失败：{}",task.error))}thread::sleep(Duration::from_millis(100));}
    queue::task_action(app.clone(),variant_id.clone(),"name_suffix".into())?;
    let before=Instant::now();
    loop {let state=queue::queue_snapshot(app.clone());let task=state.tasks.iter().find(|t|t.id==variant_id).unwrap();if task.status=="done"{ensure(task.output.as_ref().unwrap().output_path!=downloaded.output_path,"重名覆盖了输出")?;break}if task.status=="error"||before.elapsed()>Duration::from_secs(30){return Err(format!("重名继续失败：{}",task.error))}thread::sleep(Duration::from_millis(100));}
    ensure(fs::read(&downloaded.output_path).map_err(|e|e.to_string())?==before_bytes,"重名流程修改了原文件")?;
    checks.push("真实队列重名暂停、选择后缀后继续完成且不覆盖".into());
    test_lazy_collection(app, &url)?;
    checks.push("合集按需解析，独立目录保存所选原序号，保留默认目录，重复任务复用对应文件".into());
    test_bili_hold(app, &url)?;
    checks.push("本地模拟 412 后不重试，B 站单独暂停并持久化，其他站点继续，手动恢复与全局暂停相互独立".into());
    test_challenge_hold(app, &url)?;
    checks.push("授权自动同步仅接收匹配的验证请求、加密保存、单次恢复、拒绝重复和已取消事件".into());
    checks.push("模拟 YouTube 真人验证、暂停新请求、分享链接去重、其他站点继续下载和手动恢复".into());
    test_pause_resume(app,&fixture,&output_dir)?;
    checks.push("真实 yt-dlp 限速下载暂停：片段停止增长、队列停止调度、HTTP Range 续传、快速暂停继续、暂停后取消".into());
    let mut options=app.state::<queue::Queue>().data.lock().unwrap().settings.clone();options.quality_mode="balanced".into();
    let tasks=queue::AddRequest{season:None,titles:None,sources:vec![fixture.to_string_lossy().into()],kind:"transcode".into(),settings:options.clone(),metadata:None,video_format_id:None,audio_format_id:None,start:false};queue::add_tasks(app.clone(),tasks)?;
    let id=queue::queue_snapshot(app.clone()).tasks.last().unwrap().id.clone();thread::sleep(Duration::from_millis(700));ensure(queue::queue_snapshot(app.clone()).tasks.last().unwrap().status=="waiting","仅入队时启动了任务")?;
    let mut changed=options;changed.quality_mode="quality".into();queue::save_settings(app.clone(),changed)?;ensure(queue::queue_snapshot(app.clone()).tasks.last().unwrap().settings.quality_mode=="balanced","设置快照被修改")?;
    queue::task_action(app.clone(), String::new(), "pause".into())?;
    queue::task_action(app.clone(), String::new(), "resume_paused".into())?;
    ensure(queue::queue_snapshot(app.clone()).tasks.last().unwrap().status=="waiting","继续队列错误地启动了等待任务")?;
    queue::task_action(app.clone(), "download".into(), "start_waiting".into())?;
    ensure(queue::queue_snapshot(app.clone()).tasks.last().unwrap().status=="waiting","下载页启动了另一页的等待任务")?;
    queue::task_action(app.clone(), id.clone(), "start".into())?;
    let start=Instant::now();loop{let state=queue::queue_snapshot(app.clone());let task=state.tasks.iter().find(|t|t.id==id).unwrap();if task.status=="done"{break}if task.status=="error"{return Err(task.error.clone())}if start.elapsed()>Duration::from_secs(40){return Err("队列执行超时".into())}thread::sleep(Duration::from_millis(100));}
    let failed_id={let q=app.state::<queue::Queue>();let mut state=q.data.lock().unwrap();let mut sample=state.tasks.last().unwrap().clone();sample.id=queue::unique_id();sample.status="waiting".into();let id=sample.id.clone();state.tasks.push(sample);id};
    let cleared=queue::clear_tasks(app.clone(),"transcode".into())?;
    ensure(cleared>0 && Path::new(&first.output_path).exists(),"清除记录影响输出文件")?;
    ensure(queue::queue_snapshot(app.clone()).tasks.iter().any(|t|t.id==failed_id&&t.status=="waiting"),"清除记录移除了等待任务")?;
    checks.push("重名提示与后缀选择、清除已结束记录保留等待任务与文件".into());
    let persisted:queue::Snapshot=serde_json::from_slice(&fs::read(dir.join("queue.json")).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;ensure(persisted.tasks.iter().any(|t|t.id==failed_id&&t.status=="waiting"),"队列状态未持久化")?;checks.push("后端队列启动、等待任务、设置快照、完成历史持久化".into());
    let flag=Arc::new(std::sync::atomic::AtomicBool::new(false));let cancel=flag.clone();process::set_cancel(Some(flag));thread::spawn(move||{thread::sleep(Duration::from_millis(300));cancel.store(true,std::sync::atomic::Ordering::Relaxed)});let before=Instant::now();let cancelled=process::run(Path::new("powershell.exe"),vec!["-NoProfile".into(),"-Command".into(),"Start-Sleep -Seconds 30".into()],Duration::from_secs(35),|_|{});process::set_cancel(None);ensure(cancelled.is_err()&&before.elapsed()<Duration::from_secs(8),"子进程取消未及时生效")?;checks.push("取消子进程及其进程树".into());
    if std::env::var_os("VIDEOTOOL_NETWORK_TEST").is_some(){let m=probe_metadata(app,"https://www.youtube.com/watch?v=v1W9X60jc8Q",Some("http://127.0.0.1:7897"),None,None)?;let downloaded=engine::download(app.clone(),DownloadRequest{filename_codecs:false,filename_suffix:false,conflict_action:String::new(),audio_only:false,url:m.webpage_url.clone(),output_dir:output_dir.to_string_lossy().into(),proxy:Some("http://127.0.0.1:7897".into()),cookies_browser:None,cookies_file:None,quality_height:Some(360),video_format_id:None,audio_format_id:None,save_strategy:SaveStrategy::Auto,metadata:Some(m)})?;ensure(probe_media_stats(app,Path::new(&downloaded.output_path))?.duration_seconds>150.,"YouTube 输出时长不足")?;checks.push("用户提供 YouTube 视频：实际解析、完整下载、音视频输出验证".into());}
    browser_auth::self_test(app)?; checks.push("浏览器授权加密保存、解密临时文件清理、发送链接入等待队列、授权优先级及清除".into());
    checks.extend(transcode::self_test(app,&dir)?);
    test_subtitles(app,&fixture,&output_dir)?;
    checks.push("字幕：真实 VTT 转 SRT、双语时间轴、单独下载、同名保留、失败重试与临时文件清理".into());
    updater::self_test(app)?;
    checks.push("工具升级期间不切换、拒绝过期版本、恢复损坏清单、显式回滚".into());
    app_update::diagnostics::busy_test(app)?;
    checks.push("软件升级检查独立开关、忙碌提醒、取消延迟升级及暂停状态保护".into());
    Ok(checks)
}

fn test_subtitles(app:&AppHandle,fixture:&Path,output:&Path)->Result<(),String>{
    let bytes=fs::read(fixture).map_err(|e|e.to_string())?;
    let listener=std::net::TcpListener::bind("127.0.0.1:0").map_err(|e|e.to_string())?;let port=listener.local_addr().unwrap().port();
    thread::spawn(move||for stream in listener.incoming(){let Ok(mut stream)=stream else{break};let bytes=bytes.clone();thread::spawn(move||{
        let _=stream.set_read_timeout(Some(Duration::from_secs(3)));let mut buf=[0;4096];let n=stream.read(&mut buf).unwrap_or(0);let request=String::from_utf8_lossy(&buf[..n]);let path=request.split_whitespace().nth(1).unwrap_or("");
        let (kind,body)=match path{
            "/en.vtt"=>("text/vtt",b"WEBVTT\n\n00:00:00.000 --> 00:00:02.000\nHello\n\n00:00:02.000 --> 00:00:04.000\nNext\n".to_vec()),
            "/zh.vtt"=>("text/vtt","WEBVTT\n\n00:00:01.000 --> 00:00:03.000\n你好\n".as_bytes().to_vec()),
            "/video.mp4"=>("video/mp4",bytes),
            _=>("text/html",br#"<html><head><title>Subtitle fixture</title></head><body><video controls><source src="/video.mp4" type="video/mp4"><track kind="subtitles" src="/en.vtt" srclang="en"><track kind="subtitles" src="/zh.vtt" srclang="zh-CN"></video></body></html>"#.to_vec())};
        let header=format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len());let _=stream.write_all(header.as_bytes());if !request.starts_with("HEAD "){let _=stream.write_all(&body);}
    });});
    let mut settings=queue::Settings::default();settings.network.proxy_mode=network::Mode::Direct;settings.output_dir=output.to_string_lossy().into();settings.output_mode="subtitles".into();settings.subtitles.enabled=true;
    let url=format!("http://127.0.0.1:{port}/page.html");
    let first=crate::subtitles::download(app,&url,&settings,None,None)?;let original=fs::read(&first.output_path).map_err(|e|e.to_string())?;
    let text=String::from_utf8_lossy(&original);ensure(text.contains("你好\nHello")&&text.contains("你好\nNext"),"双语未按时间轴对齐")?;
    let repeated=crate::subtitles::download(app,&url,&settings,None,None)?;ensure(first.output_path==repeated.output_path,"相同字幕未复用")?;
    fs::write(&first.output_path,b"user edits").map_err(|e|e.to_string())?;
    let renamed=crate::subtitles::download(app,&url,&settings,None,None)?;ensure(first.output_path!=renamed.output_path&&fs::read(&first.output_path).unwrap()==b"user edits","字幕覆盖了旧文件")?;
    settings.subtitles.source="auto".into();ensure(crate::subtitles::download(app,&url,&settings,None,None).is_err(),"缺失自动字幕误报成功")?;
    settings.subtitles.source="manual".into();
    queue::add_tasks(app.clone(),queue::AddRequest{season:None,titles:None,sources:vec![url.clone()],kind:"download".into(),settings:settings.clone(),metadata:None,video_format_id:None,audio_format_id:None,start:true})?;
    let id=queue::queue_snapshot(app.clone()).tasks.last().unwrap().id.clone();let done=wait_task(app,&id,|t|t.status=="done")?;
    ensure(done.output.as_ref().is_some_and(|o|o.container=="srt"),"仅字幕队列输出不正确")?;
    settings.output_mode="original".into();settings.subtitles.source="auto".into();
    queue::add_tasks(app.clone(),queue::AddRequest{season:None,titles:None,sources:vec![url],kind:"download".into(),settings,metadata:None,video_format_id:None,audio_format_id:None,start:true})?;
    let id=queue::queue_snapshot(app.clone()).tasks.last().unwrap().id.clone();let failed=wait_task(app,&id,|t|t.status=="error")?;
    ensure(failed.subtitle_pending&&failed.downloaded.is_some(),"字幕失败未保留视频及重试阶段")?;
    let video=failed.downloaded.unwrap().output_path;let bytes=fs::read(&video).map_err(|e|e.to_string())?;
    queue::edit(app,&id,|t|t.settings.subtitles.source="manual".into(),true);
    queue::task_action(app.clone(),id.clone(),"retry".into())?;
    let done=wait_task(app,&id,|t|t.status=="done")?;
    ensure(!done.subtitle_pending&&done.output.as_ref().is_some_and(|o|o.output_path==video)&&fs::read(&video).unwrap()==bytes,"重试字幕改变了已下载视频")?;
    let scratch=app_data_dir(app).join("subtitle-work");ensure(!fs::read_dir(scratch).map_err(|e|e.to_string())?.flatten().any(|e|e.path().is_dir()),"字幕临时数据未清理")?;
    Ok(())
}

fn wait_task(app:&AppHandle,id:&str,predicate:impl Fn(&queue::Task)->bool)->Result<queue::Task,String>{
    let start=Instant::now();
    loop {
        let state=queue::queue_snapshot(app.clone());let t=state.tasks.iter().find(|t|t.id==id).ok_or("测试任务丢失")?;
        if predicate(t){return Ok(t.clone())}
        if t.status=="error"||start.elapsed()>Duration::from_secs(45){return Err(format!("等待任务超时或失败：{} {}",t.status,t.error))}
        thread::sleep(Duration::from_millis(50));
    }
}
fn partial_bytes(path:&Path)->u64 {
    fs::read_dir(path).into_iter().flatten().flatten().map(|e|{
        let p=e.path();if p.is_dir(){partial_bytes(&p)}else if p.extension().is_some_and(|s|s=="part"){e.metadata().map(|m|m.len()).unwrap_or(0)}else{0}
    }).sum()
}
fn test_pause_resume(app:&AppHandle,fixture:&Path,output_dir:&Path)->Result<(),String>{
    use std::sync::atomic::{AtomicUsize,Ordering};
    let mut bytes=fs::read(fixture).map_err(|e|e.to_string())?;bytes.resize(6*1024*1024,0);
    let bytes=Arc::new(bytes);let expected=bytes.clone();
    let ranges=Arc::new(AtomicUsize::new(0));let range_count=ranges.clone();
    let listener=std::net::TcpListener::bind("127.0.0.1:0").map_err(|e|e.to_string())?;let port=listener.local_addr().unwrap().port();
    thread::spawn(move||{for stream in listener.incoming(){let Ok(mut stream)=stream else{break};let bytes=bytes.clone();let ranges=ranges.clone();thread::spawn(move||{
        let _=stream.set_read_timeout(Some(Duration::from_secs(5)));let _=stream.set_write_timeout(Some(Duration::from_secs(2)));
        let mut request=[0;4096];let n=stream.read(&mut request).unwrap_or(0);let head=String::from_utf8_lossy(&request[..n]);
        let offset=head.lines().find_map(|l|l.to_ascii_lowercase().strip_prefix("range: bytes=").and_then(|v|v.split('-').next()).and_then(|v|v.parse::<usize>().ok())).unwrap_or(0).min(bytes.len());
        let range=if offset>0{ranges.fetch_add(1,Ordering::Relaxed);format!("Content-Range: bytes {}-{}/{}\r\n",offset,bytes.len()-1,bytes.len())}else{String::new()};
        let response=format!("HTTP/1.1 {}\r\nContent-Type: video/mp4\r\nAccept-Ranges: bytes\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n",if offset>0{"206 Partial Content"}else{"200 OK"},range,bytes.len()-offset);
        if stream.write_all(response.as_bytes()).is_err()||head.starts_with("HEAD "){return}
        for chunk in bytes[offset..].chunks(32768){if stream.write_all(chunk).is_err(){break}thread::sleep(Duration::from_millis(35));}
    });}});
    let url=format!("http://127.0.0.1:{port}/pause.mp4");let mut metadata=probe_metadata(app,&url,None,None,None)?;
    // Generic URLs omit codecs; supply the known fixture codecs so this test
    // checks exact resumed bytes without an unrelated MP4-to-MKV remux.
    metadata.formats[0].vcodec=Some("avc1".into());metadata.formats[0].acodec=Some("mp4a".into());
    let mut settings=queue::queue_snapshot(app.clone()).settings;settings.output_dir=output_dir.to_string_lossy().into();settings.concurrency=1;
    queue::save_settings(app.clone(),settings.clone())?;
    let add=|source:String,metadata:Option<ProbeResult>|queue::add_tasks(app.clone(),queue::AddRequest{season:None,titles:None,sources:vec![source],kind:"download".into(),settings:settings.clone(),metadata,video_format_id:None,audio_format_id:None,start:true});
    add(url.clone(),Some(metadata.clone()))?;
    let id=queue::queue_snapshot(app.clone()).tasks.last().unwrap().id.clone();let downloads=app_data_dir(app).join("downloads");
    wait_task(app,&id,|t|t.status=="running"&&partial_bytes(&downloads)>131072)?;
    queue::task_action(app.clone(),String::new(),"pause".into())?;
    let paused=wait_task(app,&id,|t|t.status=="paused")?;
    ensure(paused.error.is_empty()&&paused.speed.is_empty(),"暂停状态仍显示错误或下载速度")?;
    let size=partial_bytes(&downloads);ensure(size>0,"暂停没有保留下载片段")?;
    add(format!("http://127.0.0.1:{port}/pending.mp4"),None)?;
    let pending=queue::queue_snapshot(app.clone()).tasks.last().unwrap().id.clone();
    thread::sleep(Duration::from_secs(2));
    ensure(size==partial_bytes(&downloads),"暂停后仍在写入下载片段")?;
    ensure(queue::queue_snapshot(app.clone()).tasks.iter().find(|t|t.id==pending).unwrap().status=="queued","暂停后仍启动新任务")?;
    queue::task_action(app.clone(),pending,"cancel".into())?;
    queue::task_action(app.clone(),String::new(),"resume_paused".into())?;
    wait_task(app,&id,|t|t.status=="running"&&range_count.load(Ordering::Relaxed)>0&&partial_bytes(&downloads)>size)?;
    queue::task_action(app.clone(),String::new(),"pause".into())?;
    queue::task_action(app.clone(),String::new(),"resume_paused".into())?;
    let done=wait_task(app,&id,|t|t.status=="done")?;
    ensure(fs::read(&done.output.unwrap().output_path).map_err(|e|e.to_string())?==*expected,"续传后的文件不完整")?;
    let url=format!("http://127.0.0.1:{port}/cancel-paused.mp4");
    add(url,None)?;let id=queue::queue_snapshot(app.clone()).tasks.last().unwrap().id.clone();
    wait_task(app,&id,|t|t.status=="running"&&partial_bytes(&downloads)>131072)?;
    queue::task_action(app.clone(),String::new(),"pause".into())?;
    wait_task(app,&id,|t|t.status=="paused")?;
    queue::task_action(app.clone(),id.clone(),"cancel".into())?;
    ensure(queue::queue_snapshot(app.clone()).tasks.iter().find(|t|t.id==id).unwrap().status=="cancelled","暂停任务无法取消")?;
    queue::task_action(app.clone(),String::new(),"resume_paused".into())?;
    Ok(())
}

// Count page requests independently of the progress UI. A 600 ms page response
// makes a second extraction observable even on a machine with no internet.
fn test_preview_reuse(app: &AppHandle, fixture: &Path, dir: &Path) -> Result<(), String> {
    #[derive(Default)]
    struct State {
        pages: usize,
        reject_next: bool,
        rejected: usize,
        first_media: Option<Instant>,
    }
    let state = Arc::new(Mutex::new(State::default()));
    let server = state.clone();
    let bytes = fs::read(fixture).map_err(|e| e.to_string())?;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}/preview.html");
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(4)));
            let mut buf = [0; 4096];
            let n = stream.read(&mut buf).unwrap_or_default();
            let request = String::from_utf8_lossy(&buf[..n]);
            let path = request.split_whitespace().nth(1).unwrap_or_default();
            let (status, kind, body) = if path == "/preview.html" {
                let number = { let mut st = server.lock().unwrap(); st.pages += 1; st.pages };
                thread::sleep(Duration::from_millis(600));
                ("200 OK", "text/html; charset=utf-8", format!(
                    "<html><head><title>预览测试 🎬</title></head><body><video controls src=\"http://127.0.0.1:{port}/sample.mp4?revision={number}\"></video></body></html>"
                ).into_bytes())
            } else if path.starts_with("/sample.mp4") {
                let mut st = server.lock().unwrap();
                if st.reject_next {
                    st.reject_next = false;
                    st.rejected += 1;
                    ("403 Forbidden", "text/plain", Vec::new())
                } else {
                    if request.starts_with("GET ") { st.first_media.get_or_insert_with(Instant::now); }
                    ("200 OK", "video/mp4", bytes.clone())
                }
            } else { ("404 Not Found", "text/plain", Vec::new()) };
            let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            if !request.starts_with("HEAD ") { let _ = stream.write_all(&body); }
        }
    });
    let (metadata, _) = probe_metadata_core(app, &url, None, None, None, ProbeMode::Quick)?;
    let mut results = Vec::new();
    for (mode, expected_pages) in [("reuse", 0), ("expired", 1), ("normal", 1)] {
        let output_dir = dir.join(mode);
        fs::create_dir_all(&output_dir).map_err(|e| e.to_string())?;
        let before = {
            let mut st = state.lock().unwrap();
            st.first_media = None;
            st.reject_next = mode == "expired";
            st.pages
        };
        let start = Instant::now();
        let downloaded = engine::download(app.clone(), DownloadRequest {
            filename_codecs: false, filename_suffix: false, conflict_action: String::new(),
            audio_only: false, url: url.clone(), output_dir: output_dir.to_string_lossy().into(),
            proxy: None, cookies_browser: None, cookies_file: None, quality_height: None,
            video_format_id: None, audio_format_id: None, save_strategy: SaveStrategy::Auto,
            metadata: Some(metadata.clone()),
        })?;
        ensure(!downloaded.skipped && Path::new(&downloaded.output_path).is_file(), "复用测试未生成视频")?;
        let st = state.lock().unwrap();
        let first = st.first_media.ok_or("复用测试未收到视频请求")?.duration_since(start).as_millis();
        let pages = st.pages - before;
        results.push(serde_json::json!({"mode":mode,"page_requests":pages,"media_request_ms":first,"rejected":st.rejected}));
        atomic_json(&dir.join("reuse-timing.json"), &results)?;
        if pages != expected_pages || (mode == "expired" && st.rejected != 1) {
            return Err(format!("解析复用异常 {mode}，重复网页请求 {pages} 次，期望 {expected_pages} 次"));
        }
    }
    Ok(())
}

fn test_lazy_collection(app: &AppHandle, local_url: &str) -> Result<(), String> {
    // Use distinct paths served by the existing loopback video fixture.
    let original = queue::queue_snapshot(app.clone()).settings;
    let mut settings = original.clone();
    settings.concurrency = 1;
    queue::save_settings(app.clone(), settings.clone())?;
    queue::task_action(app.clone(), String::new(), "pause".into())?;
    let sources = ["collection-B.mp4", "collection-A.mp4"]
        .map(|path| local_url.replace("sample.mp4", path));
    let name = "测试合集·按顺序";
    let folder = Path::new(&original.output_dir).join(name);
    let batch = || queue::AddRequest {
        season: Some(queue::SeasonBatch {
            name: name.into(), total: 57, positions: vec![4, 32], covers: vec![None, None],
        }),
        sources: sources.to_vec(), titles: Some(vec!["选中项乙".into(), "选中项甲".into()]),
        kind: "download".into(), settings: settings.clone(), metadata: None,
        video_format_id: None, audio_format_id: None, start: true,
    };
    let added = queue::add_tasks(app.clone(), batch())?;
    let snapshot = queue::queue_snapshot(app.clone());
    ensure(added == 2 && snapshot.paused, "提交合集时改变了暂停状态")?;
    let pair = &snapshot.tasks[snapshot.tasks.len() - 2..];
    ensure(folder.is_dir() && snapshot.settings.output_dir == original.output_dir
        && pair.iter().all(|t| Path::new(&t.settings.output_dir) == folder), "合集目录与下载目录不正确")?;
    ensure(queue::add_tasks(app.clone(), batch())? == 0, "重复提交合集时创建了额外任务")?;
    ensure(pair.iter().all(|t| t.status == "queued" && t.metadata.is_none())
        && pair[0].source == sources[0] && pair[1].source == sources[1]
        && pair[0].title == "选中项乙" && pair[1].title == "选中项甲", "提前解析了合集或顺序不正确")?;
    queue::task_action(app.clone(), String::new(), "resume_paused".into())?;
    wait_task(app, &pair[0].id, |t| t.status == "running")?;
    let live = queue::queue_snapshot(app.clone());
    let second = live.tasks.last().ok_or("合集任务丢失")?;
    ensure(second.id == pair[1].id && second.status == "queued" && second.metadata.is_none(),
        "没有空闲下载位置时提前解析了第二条")?;
    for (task, expected) in pair.iter().zip(["004 - ", "032 - "]) {
        let result = wait_task(app, &task.id, |t| t.status == "done")?;
        ensure(result.metadata.is_some() && result.title != task.title, "下载时未解析单集或未更新标题")?;
        let output = result.output.ok_or("没有合集输出")?;
        let path = Path::new(&output.output_path);
        ensure(path.is_file() && path.parent() == Some(folder.as_path())
            && path.file_name().is_some_and(|n| n.to_string_lossy().starts_with(expected)), "未使用合集原始编号")?;
    }
    let mut repeat = batch();
    repeat.sources.truncate(1);
    repeat.titles.as_mut().unwrap().truncate(1);
    repeat.season.as_mut().unwrap().positions.truncate(1);
    repeat.season.as_mut().unwrap().covers.truncate(1);
    queue::add_tasks(app.clone(), repeat)?;
    let id = queue::queue_snapshot(app.clone()).tasks.last().unwrap().id.clone();
    let repeated = wait_task(app, &id, |t| t.status == "done")?;
    ensure(repeated.output.is_some_and(|o| o.skipped), "按原编号重复提交时没有复用原文件")?;
    queue::save_settings(app.clone(), original)
}

fn test_challenge_hold(app: &AppHandle, local_url: &str) -> Result<(), String> {
    let mut settings = queue::queue_snapshot(app.clone()).settings;
    // Even a failed guard must never reach a public site during this test.
    settings.network.proxy_mode = network::Mode::Manual;
    settings.network.proxy = "http://127.0.0.1:9".into();
    let url = "https://www.youtube.com/watch?v=mockexample";
    let refused: Result<(), String> = Err(browser_auth::friendly_error(
        "ERROR: [youtube] example: Sign in to confirm you're not a bot"));
    ensure(youtube::finish(app, youtube::Permit::Normal, &refused).held, "未识别 YouTube 验证")?;
    let added = queue::add_tasks(app.clone(), queue::AddRequest {
        season: None,
        titles: None,
        sources: vec![format!("{url}&pp=from-search"), format!("{url}&si=shared")],
        kind:"download".into(), settings:settings.clone(), metadata:None,
        video_format_id:None, audio_format_id:None, start:true,
    })?;
    ensure(added == 1, "YouTube 分享参数未去重")?;
    let held = queue::queue_snapshot(app.clone()).tasks.last().unwrap().id.clone();
    let probe = tauri::async_runtime::block_on(probe_video(app.clone(), ProbeRequest {
        full:false, retry:false, retry_revision:None, preview_id:None, network:settings.network.clone(),
        url:url.into(), cookies_browser:None, cookies_file:None,
    }));
    ensure(probe.unwrap_err() == youtube::VERIFY, "暂停期间仍启动了自动解析")?;
    settings.network.proxy_mode = network::Mode::Direct;
    let dir = app_data_dir(app).join("other-site");
    fs::create_dir_all(&dir).map_err(|e|e.to_string())?;
    settings.output_dir = dir.to_string_lossy().into();
    queue::add_tasks(app.clone(), queue::AddRequest {
        season: None,
        titles: None,
        sources: vec![local_url.into()], kind:"download".into(), settings, metadata:None,
        video_format_id:None, audio_format_id:None, start:true,
    })?;
    let id = queue::queue_snapshot(app.clone()).tasks.last().unwrap().id.clone();
    wait_task(app, &id, |t| t.status=="done")?;
    ensure(queue::queue_snapshot(app.clone()).tasks.iter().any(|t|t.id == held && t.status == "queued"),
        "暂停后仍调度了 YouTube 任务")?;
    queue::task_action(app.clone(), held, "cancel".into())?;
    browser_auth::test_verification()?;
    let revision = youtube::youtube_status().revision;
    ensure(youtube::begin_checked(app, true, true, Some(revision + 1)).is_err(), "接受了过期验证事件")?;
    let trial = youtube::begin_checked(app, true, true, Some(revision))?;
    ensure(youtube::begin_checked(app, true, true, Some(revision)).is_err(), "允许重复试探请求")?;
    youtube::finish(app, trial, &Ok(()));
    ensure(youtube::youtube_status().reason.is_none(), "成功后未解除验证状态")
}

fn test_bili_hold(app: &AppHandle, local_url: &str) -> Result<(), String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    // Only loopback is used. Count actual requests, not just the UI status.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let calls = hits.clone();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done = stop.clone();
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let server = thread::spawn(move || {
        let start = Instant::now();
        while !done.load(Ordering::Relaxed) && start.elapsed().as_secs() < 50 {
            let Ok((mut socket, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(10));
                continue;
            };
            calls.fetch_add(1, Ordering::Relaxed);
            let _ = socket.set_nonblocking(false);
            let _ = socket.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = socket.read(&mut [0;4096]);
            let _ = socket.write_all(b"HTTP/1.1 412 Precondition Failed\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
        }
    });
    let deny = |site| {
        let url = format!("http://{addr}/denied");
        let args = ["--disable","-fsS","--noproxy","*","--max-time","3","--",&url]
            .into_iter().map(Into::into).collect();
        process::run_with_input(Path::new("curl.exe"),args,Duration::from_secs(5),None,site,|_|{})
    };
    ensure(deny(None).is_err() && !queue::bili::blocked(app), "其他站点的 412 触发 B 站暂停")?;
    ensure(deny(Some(app)).is_err() && queue::bili::blocked(app), "B 站 412 未触发保护")?;
    ensure(deny(Some(app)).is_err() && hits.load(Ordering::Relaxed)==2, "412 后再次发送了请求")?;
    let mut settings = queue::queue_snapshot(app.clone()).settings;
    let folder = app_data_dir(app).join("bili-hold-test");
    fs::create_dir_all(&folder).map_err(|e|e.to_string())?;
    settings.output_dir = folder.to_string_lossy().into_owned();
    // Even a broken scheduler could only reach the test proxy.
    settings.network = network::ProxySettings {proxy_mode:network::Mode::Manual, proxy:addr.to_string()};
    let add = |source: &str, settings| -> Result<String, String> {
        let count = queue::add_tasks(app.clone(),queue::AddRequest {
            sources:vec![source.into()],kind:"download".into(),settings, start:true, season:None,
            titles:None,metadata:None,video_format_id:None,audio_format_id:None
        })?;
        ensure(count==1,"测试任务未加入")?;
        Ok(queue::queue_snapshot(app.clone()).tasks.last().unwrap().id.clone())
    };
    let held = add("https://www.bilibili.com/video/BV1Demo00001", settings.clone())?;
    settings.network.proxy_mode=network::Mode::Direct;
    let other = add(&local_url.replace("sample.mp4","unrelated.mp4"),settings)?;
    wait_task(app, &other, |t| t.status=="done")?;
    let bytes=fs::read(app_data_dir(app).join("queue.json")).map_err(|e|e.to_string())?;
    let mut persisted:queue::Snapshot=serde_json::from_slice(&bytes).map_err(|e|e.to_string())?;
    ensure(persisted.bili_guard.blocked && !persisted.paused &&
        persisted.tasks.iter().any(|t|t.id==held && t.status=="queued" && t.metadata.is_none()),
        "B 站保护丢失或占用下载位置")?;
    queue::restore(&mut persisted);
    ensure(persisted.bili_guard.blocked && hits.load(Ordering::Relaxed)==2,"重启解除保护或重复请求")?;
    queue::task_action(app.clone(),String::new(),"pause".into())?;
    // Simulate the last seconds of a break. Manual recovery must not override it.
    {
        let q = app.state::<queue::Queue>();
        let mut state = q.data.lock().unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        state.bili_guard.rest_until = now + 2;
    }
    queue::bili::resume_bili(app.clone())?;
    ensure(!queue::bili::blocked(app) && queue::queue_snapshot(app.clone()).paused,"恢复 B 站误改全局暂停")?;
    queue::task_action(app.clone(),String::new(),"resume_paused".into())?;
    thread::sleep(Duration::from_millis(250));
    ensure(hits.load(Ordering::Relaxed)==2 && queue::queue_snapshot(app.clone()).tasks.iter()
        .any(|t|t.id==held && t.status=="queued"),"休息结束前提前调度")?;
    // After the deadline a real yt-dlp worker sees one 412 at the loopback proxy.
    // The triggering job itself must be resumable, not failed or cancelled.
    let start = Instant::now();
    loop {
        let state=queue::queue_snapshot(app.clone());
        let task=state.tasks.iter().find(|t|t.id==held).ok_or("B 站任务丢失")?;
        if state.bili_guard.blocked && task.status=="queued" {break;}
        if start.elapsed()>Duration::from_secs(18) || matches!(task.status.as_str(),"error"|"cancelled") {
            return Err(format!("休息结束或 412 处理失败：{}，{}，请求次数 {}",task.status,task.error,hits.load(Ordering::Relaxed)));
        }
        thread::sleep(Duration::from_millis(60));
    }
    thread::sleep(Duration::from_millis(1150));
    ensure(hits.load(Ordering::Relaxed)==3 && queue::bili::blocked(app),"触发 412 的下载自动重试")?;
    queue::task_action(app.clone(),held,"cancel".into())?;
    queue::bili::resume_bili(app.clone())?;
    stop.store(true,Ordering::Relaxed);
    let _ = server.join();
    Ok(())
}

