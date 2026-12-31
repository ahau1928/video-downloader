use crate::*;
fn format(id:&str,vc:&str,ac:&str,height:u64)->FormatInfo{FormatInfo{language:None,language_preference:None,format_note:None,format_id:id.into(),ext:Some(if vc=="none"{"m4a"}else{"mp4"}.into()),vcodec:Some(vc.into()),acodec:Some(ac.into()),height:Some(height),fps:Some(30.),tbr:Some(1000.),filesize:None,filesize_approx:None,abr:Some(128.)}}
fn metadata(formats:Vec<FormatInfo>)->ProbeResult{ProbeResult{submitted_url:String::new(),id:"one".into(),title:"test".into(),webpage_url:"https://example.com/video".into(),extractor:"test".into(),thumbnail:None,duration_string:None,anonymous:false,quick:false,best_height:None,best_vcodec:None,should_save_mkv:false,formats}}
#[test]fn combined_stream_is_video(){let m=metadata(vec![format("combined","avc1","mp4a",1080),format("audio","none","mp4a",0)]);let s=select_download_formats(&m,None,None,None,&SaveStrategy::Auto);assert!(!s.audio_only);assert!(!s.use_mkv);assert_eq!(s.format_selector,"combined");}
#[test]fn separated_streams_are_merged(){let m=metadata(vec![format("video","avc1","none",1080),format("audio","none","mp4a",0)]);let s=select_download_formats(&m,None,None,None,&SaveStrategy::Auto);assert_eq!(s.format_selector,"video+audio");}
#[test]fn vimeo_hls_unknown_audio_is_not_discarded(){
    let audio=parse_format(&serde_json::json!({"format_id":"hls-audio-English","vcodec":"none","acodec":null,"ext":"mp4"})).unwrap();
    assert!(format_has_audio(&audio));assert_eq!(audio.acodec,None);
    let m=metadata(vec![format("video","avc1","none",1080),audio]);
    let s=select_download_formats(&m,None,None,None,&SaveStrategy::Auto);
    assert_eq!(s.format_selector,"video+hls-audio-English");assert!(s.use_mkv);
    let manual=select_download_formats(&m,None,Some("video"),Some("hls-audio-English"),&SaveStrategy::Auto);
    assert_eq!(manual.format_selector,s.format_selector);
    assert_eq!(best_audio_format(&m,false).unwrap().format_id,"hls-audio-English");
}
#[test]fn missing_codec_does_not_override_explicit_silence(){
    assert!(!format_has_audio(&format("silent","none","none",0)));
    let unknown=parse_format(&serde_json::json!({"format_id":"unknown"})).unwrap();assert!(!format_has_audio(&unknown));
    let missing=parse_format(&serde_json::json!({"format_id":"audio","vcodec":"none"})).unwrap();assert!(format_has_audio(&missing));
}
#[test]fn height_limit_preserves_best_resolution(){let m=metadata(vec![format("vp9","vp9","none",1080),format("h264","avc1","none",720),format("audio","none","mp4a",0)]);let s=select_download_formats(&m,Some(1080),None,None,&SaveStrategy::Auto);assert_eq!(s.video.unwrap().format_id,"vp9");let limited=select_download_formats(&m,Some(720),None,None,&SaveStrategy::Auto);assert_eq!(limited.video.unwrap().height,Some(720));}
#[test]fn audio_only_is_detected(){let m=metadata(vec![format("audio","none","mp4a",0)]);assert!(select_download_formats(&m,None,None,None,&SaveStrategy::Auto).audio_only);}
#[test]fn invalid_explicit_video_id_cannot_choose_audio(){let m=metadata(vec![format("video","avc1","none",1080),format("audio","none","mp4a",0)]);let s=select_download_formats(&m,None,Some("audio"),None,&SaveStrategy::Auto);assert_eq!(s.video.unwrap().format_id,"video");}
#[test]fn url_arguments_are_validated(){assert!(validate_url("--exec=calc").is_err());assert!(validate_url("file:///C:/secret").is_err());assert!(validate_url("https://www.youtube.com/watch?v=abc").is_ok());}
#[test]fn atomic_json_replaces_existing(){let root=std::env::temp_dir().join(queue::unique_id());let path=root.join("state.json");atomic_json(&path,&serde_json::json!({"n":1})).unwrap();atomic_json(&path,&serde_json::json!({"n":2})).unwrap();let v:Value=serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();assert_eq!(v["n"],2);fs::remove_dir_all(root).unwrap();}
#[test]
fn equal_resolution_prefers_mp4_pair_over_vp9() {
    let mut vp = format("625", "vp09.00.50.08", "none", 2160); vp.fps=Some(60.); vp.tbr=Some(20000.);
    let m=metadata(vec![vp, format("401","av01.0.12M.08","none",2160),format("251","none","opus",0),format("140","none","mp4a.40.2",0)]);
    let s=select_download_formats(&m,None,None,None,&SaveStrategy::Auto);
    assert_eq!(s.format_selector,"401+140"); assert!(!s.use_mkv);
    let manual=select_download_formats(&m,None,Some("625"),Some("251"),&SaveStrategy::Auto);
    assert_eq!(manual.format_selector,"625+251"); assert!(manual.use_mkv);
}
#[test]
fn mp4_preference_never_lowers_resolution() {
    let m=metadata(vec![format("vp9","vp9","none",2160),format("av1","av01","none",1080),format("aac","none","mp4a",0)]);
    let s=select_download_formats(&m,None,None,None,&SaveStrategy::Auto);
    assert_eq!(s.video.unwrap().format_id,"vp9"); assert!(s.use_mkv);
}
#[test]
fn av1_with_opus_uses_mkv_and_silent_av1_uses_mp4() {
    let m=metadata(vec![format("av1","av01","none",2160),format("opus","none","opus",0)]);
    assert!(select_download_formats(&m,None,None,None,&SaveStrategy::Auto).use_mkv);
    let silent=metadata(vec![format("av1","av01","none",2160)]);
    assert!(!select_download_formats(&silent,None,None,None,&SaveStrategy::Auto).use_mkv);
}
#[test]
fn old_settings_default_to_clean_names() {
    let settings:queue::Settings=serde_json::from_value(serde_json::json!({"output_dir":"C:/Videos"})).unwrap();
    assert!(!settings.filename_suffix);
}
#[test]
fn format_sizes_are_preserved() {
    let f=parse_format(&serde_json::json!({"format_id":"401","filesize":1234,"filesize_approx":1500})).unwrap();
    assert_eq!(f.filesize,Some(1234));assert_eq!(f.filesize_approx,Some(1500));
}
#[test]
fn filename_suffix_is_human_readable() {
    let v=format("401","av01.0.12M.08","none",2160);
    let a=format("140","none","mp4a.40.2",0);
    assert_eq!(engine::format_suffix(Some(&v),Some(&a),false,true),"2160p_AV1_AAC");
}
#[test]
fn bili_access_errors_are_not_login_requirements() {
    assert!(!bili_retryable("HTTP Error 412"));
    assert_eq!(bili_error("HTTP Error 412"), BILI_412);
    assert!(bili_retryable("stale login cookies"));
    assert!(!is_bilibili("https://bilibili.com.example.org/video/test"));
}
#[test]
fn bili_denial_is_detected_without_false_positives_or_retries() {
    for raw in [
        "ERROR: HTTP Error 412: Precondition Failed",
        "WARNING: HTTP/2 412",
        "curl: (22) The requested URL returned error: 412",
        "ERROR: [BiliBili] xyz: Request is blocked by server (412), please add cookies, wait and try later.",
        "ERROR: BiliBili API code: -412",
        r#"{"code":-412,"message":"请求被拦截"}"#,
        BILI_412,
    ] {
        assert!(is_bili_412(raw), "{raw}");
        assert!(!bili_retryable(&format!("{raw} (login cookies unavailable)")));
        assert_eq!(bili_error(raw), BILI_412);
    }
    for raw in [
        "curl: (28) Operation timed out after 412 milliseconds", "HTTP Error 4120",
        "HTTP Error 403: BV412example", "https://www.bilibili.com/video/BV1412?p=412",
        "Unable to connect to http://127.0.0.1:412", "第 412 集 - HTTP 412.mp4",
        "NAME_CONFLICT:{\"existing\":\"HTTP 412 - title.mp4\"}", "错误码 -4123",
        "HTTP 429", "B 站请求已暂停，请确认网站恢复后手动继续。",
    ] {
        assert!(!is_bili_412(raw), "{raw}");
    }
}
#[test]
fn bili_policy_is_domain_scoped_and_also_covers_short_links() {
    for url in ["https://bilibili.com/video/1","https://space.bilibili.com./1",
        "HTTP://B23.TV/abc", "https://www.b23.tv/abc"] {
        assert!(is_bilibili(url), "{url}");
    }
    for url in ["https://fakeb23.tv/", "https://b23.tv.example.org/",
        "https://example.org/?url=https://bilibili.com", "file://bilibili.com/user/412.mp4"] {
        assert!(!is_bilibili(url), "{url}");
    }
    for transfer in [true, false] {
        let args = request_retry_args(true, transfer);
        for opt in ["--retries","--fragment-retries","--extractor-retries"] {
            assert!(args.windows(2).any(|pair| pair == [opt, "0"]));
        }
        assert!(args.contains(&"--abort-on-unavailable-fragments"));
    }
    assert!(request_retry_args(false,false).is_empty());
    assert_eq!(request_retry_args(false,true),["--retries","3","--fragment-retries","3"]);
}
#[test]
fn suffix_defaults_to_resolution_without_codecs() {
    let v=format("401","av01.0.12M.08","none",2160);
    let a=format("140","none","mp4a.40.2",0);
    assert_eq!(engine::format_suffix(Some(&v),Some(&a),false,false),"2160p");
    let settings:queue::Settings=serde_json::from_value(serde_json::json!({"filename_suffix":true})).unwrap();
    assert!(settings.filename_suffix);assert!(!settings.filename_codecs);
}

#[test]fn original_audio_beats_codec_bitrate_and_drc(){
 let mut original=format("original","none","opus",0);original.language=Some("en-US".into());original.language_preference=Some(10.);original.abr=Some(100.);
 let mut dub=format("dub","none","mp4a",0);dub.language=Some("ar".into());dub.abr=Some(320.);
 let mut drc=original.clone();drc.format_id="original-drc".into();drc.abr=Some(400.);
 let m=metadata(vec![format("v","av01","none",2160),dub,original,drc]);
 let selected=select_download_formats(&m,None,None,None,&SaveStrategy::Auto);
 assert_eq!(selected.audio.unwrap().format_id,"original");assert!(selected.use_mkv);
 assert_eq!(best_audio_format(&m,false).unwrap().format_id,"original");
 assert_eq!(select_download_formats(&m,None,None,Some("dub"),&SaveStrategy::Auto).audio.unwrap().format_id,"dub");
}
#[test]fn audio_metadata_roundtrip_and_default_fallback(){
 let a=parse_format(&serde_json::json!({"format_id":"140","vcodec":"none","acodec":"mp4a","ext":"m4a","language":"en","language_preference":5,"format_note":"English (default)"})).unwrap();
 let restored:FormatInfo=serde_json::from_value(serde_json::to_value(&a).unwrap()).unwrap();assert_eq!(restored.language.as_deref(),Some("en"));
 let m=metadata(vec![format("other","none","mp4a",0),restored]);assert_eq!(preferred_audio_for_video(&m,None).unwrap().format_id,"140");
}

#[test]fn generic_hls_default_is_not_original_language(){
 let hls=parse_format(&serde_json::json!({"format_id":"234","vcodec":"none","acodec":null,"format_note":"Default, high"})).unwrap();
 let mut normal=format("140","none","mp4a",0);normal.language_preference=Some(-1.);
 let mut drc=normal.clone();drc.format_id="140-drc".into();drc.abr=Some(129.);
 let m=metadata(vec![hls,drc,normal]);assert_eq!(preferred_audio_for_video(&m,None).unwrap().format_id,"140");
}

#[test]
fn a_short_link_can_reuse_its_preview_but_an_unrelated_link_cannot() {
    let mut preview = metadata(Vec::new());
    assert!(preview.matches_source(&preview.webpage_url));
    preview.submitted_url = "https://youtu.be/example".to_string();
    assert!(preview.matches_source("https://youtu.be/example"));
    assert!(!preview.matches_source("https://youtu.be/another"));
}

#[test]
fn youtube_quick_pass_is_limited_to_watch_links() {
    for url in ["https://www.youtube.com/watch?v=one", "https://youtu.be/one", "https://m.youtube.com/shorts/one"] {
        assert!(youtube_vod_link(url));
    }
    for url in ["https://www.youtube.com/live/one", "https://youtube.com.example.com/watch?v=one", "https://vimeo.com/one"] {
        assert!(!youtube_vod_link(url));
    }
}

#[test]
fn youtube_quick_pass_requires_video_audio_and_vod() {
    let mut info = serde_json::json!({"formats":[
        {"vcodec":"av01","acodec":"none","height":2160}, {"vcodec":"none","acodec":"mp4a"}
    ]});
    assert!(complete_youtube_preview(&info));
    info["live_status"] = "is_live".into();
    assert!(!complete_youtube_preview(&info));
    info["live_status"] = "not_live".into();
    info["formats"][0]["height"] = 360.into();
    assert!(complete_youtube_preview(&info));
    let combined = serde_json::json!({"formats":[{"vcodec":"avc1","acodec":"mp4a"}]});
    assert!(complete_youtube_preview(&combined));
    info["formats"][0]["height"] = 2160.into();
    info["formats"][1]["acodec"] = "none".into();
    assert!(!complete_youtube_preview(&info));
}

#[test]
fn reuse_is_bound_to_the_exact_video_route_and_formats() {
    let mut m = metadata(vec![]);
    let url = "https://example.com/test-cache";
    m.submitted_url = url.to_owned();
    let info = serde_json::json!({"id":"one","title":"测试 🎬","webpage_url":url,
        "formats":[{"format_id":"401","url":"https://cdn.example.com/video?secret=1"},
                   {"format_id":"140","url":"https://cdn.example.com/audio"}]});
    let ctx = || reuse::context(url, None, &[]);
    reuse::save(ctx(), &m, &info, 200);
    let bytes = reuse::lookup(ctx(), &m, "401+140").unwrap();
    assert!(bytes.is_ascii());
    let replay: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(replay["title"], info["title"]);
    assert!(replay.get("webpage_url").is_none());
    assert_eq!(replay["formats"], info["formats"]);
    assert!(!serde_json::to_string(&m).unwrap().contains("secret"));
    assert!(reuse::lookup(ctx(), &m, "401+141").is_none());
    assert!(reuse::lookup(reuse::context(url, Some("http://localhost:5555"), &[]), &m, "401").is_none());
    assert!(reuse::lookup(reuse::context("https://example.com/other", None, &[]), &m, "401").is_none());
    m.id = "other".into();
    assert!(reuse::lookup(ctx(), &m, "401").is_none());
    m.id = "one".into();
    reuse::save(ctx(), &m, &info, 200);
    reuse::invalidate(&bytes);
    assert!(reuse::lookup(ctx(), &m, "401").is_some(), "old errors must not evict a newer parse");
    let mut live = info;
    live["is_live"] = true.into();
    reuse::save(ctx(), &m, &live, 200);
    assert!(reuse::lookup(ctx(), &m, "401").is_none());
}

#[test]
fn reuse_checks_cookie_contents_and_skips_unversioned_browser_profiles() {
    let url = "https://example.com/auth";
    assert!(reuse::context(url, None, &["--cookies-from-browser".into(), "edge".into()]).is_none());
    let p = std::env::temp_dir().join(queue::unique_id());
    let args = ["--cookies".into(), p.clone().into_os_string()];
    fs::write(&p, b"sample-a").unwrap();
    let first = reuse::context(url, None, &args);
    assert!(first.is_some() && first != reuse::context(url, None, &[]));
    assert!(first == reuse::context(url, None, &args));
    fs::write(&p, b"sample-b").unwrap();
    assert!(first != reuse::context(url, None, &args));
    fs::remove_file(p).unwrap();
    assert!(reuse::context(url, None, &args).is_none());
}

#[test]
fn refresh_only_for_download_source_errors() {
    let site = "https://www.bilibili.com/video/BV1Demo00001";
    assert!(reuse::needs_refresh(site, "ERROR: HTTP Error 403: Forbidden"));
    assert!(reuse::needs_refresh(site, "Requested format is not available"));
    let denied = "unable to open url: HTTP Error 412: Precondition Failed";
    assert!(!reuse::needs_refresh(site, denied));
    assert!(reuse::needs_refresh("https://example.org/video", denied));
    for msg in ["任务已取消", "no space left on device", "permission denied", "HTTP Error 429", "unable to open url HTTP Error 429", youtube::VERIFY] {
        assert!(!reuse::needs_refresh(site, msg));
    }
}
