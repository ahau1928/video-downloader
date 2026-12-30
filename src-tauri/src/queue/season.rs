//! Only validated directory components and numeric positions may affect output paths.
use serde::{Deserialize, Deserializer, Serialize};
use std::{collections::HashSet, fs, path::Path};

#[derive(Deserialize)]
pub struct SeasonBatch {
    pub name: String,
    pub total: u32,
    pub positions: Vec<u32>,
    pub covers: Vec<Option<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Season {
    pub name: String,
    pub total: u32,
    pub position: u32,
    #[serde(default, deserialize_with = "read_cover")]
    pub cover: Option<String>,
}

fn read_cover<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(d)?.as_deref().and_then(crate::bili_season::cover_url))
}

const BAD_FOLDER: &str = "无法安全使用合集目录，请检查目录名和保存位置。";
const BAD_BATCH: &str = "合集序号与视频列表不匹配，请重新读取合集。";

pub(crate) fn folder_name(raw: &str) -> Result<String, String> {
    if raw.chars().count() > 256 { return Err(BAD_FOLDER.into()); }
    let mut folder = String::new();
    let mut units = 0;
    for ch in raw.trim().chars() {
        units += ch.len_utf16();
        if units > 96 { break; }
        folder.push(if ch.is_control() || "<>:\"/\\|?*".contains(ch) { '_' } else { ch });
    }
    let name = folder.trim_end_matches(['.', ' ']);
    if name.is_empty() { return Err(BAD_FOLDER.into()); }
    // Windows treats device names as reserved even before a file extension.
    let base = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let reserved = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$")
        || base.strip_prefix("COM").or_else(|| base.strip_prefix("LPT"))
            .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
        || name.eq_ignore_ascii_case(".video-downloader");
    if !reserved { return Ok(name.into()); }
    let mut prefixed = format!("_{name}");
    if prefixed.encode_utf16().count() > 96 { prefixed.pop(); }
    Ok(prefixed.trim_end_matches(['.', ' ']).into())
}

fn prefix(position: u32, total: u32) -> String {
    let width = total.to_string().len().max(3);
    format!("{position:0width$} - ")
}

impl SeasonBatch {
    pub(super) fn validate(&self, count: usize) -> Result<(), String> {
        let mut seen = HashSet::new();
        if count == 0 || self.positions.len() != count || self.covers.len() != count ||
            self.positions.iter().any(|&n| n == 0 || n > self.total || !seen.insert(n)) {
            return Err(BAD_BATCH.into());
        }
        folder_name(&self.name)?;
        Ok(())
    }

    pub(super) fn directory(&self, base: &str) -> Result<String, String> {
        let dir = Path::new(base).join(folder_name(&self.name)?);
        let _guard = open_folder(&dir, &self.name)?;
        Ok(dir.to_string_lossy().into_owned())
    }

    pub(super) fn prefix(&self, index: usize) -> String {
        prefix(self.positions[index], self.total)
    }

    pub(super) fn entry(&self, index: usize) -> Season {
        Season {
            name: self.name.clone(),
            total: self.total,
            position: self.positions[index],
            cover: self.covers[index].as_deref().and_then(crate::bili_season::cover_url),
        }
    }
}

impl Season {
    pub(crate) fn prefix(&self) -> String {
        prefix(self.position, self.total)
    }

    pub(super) fn open(&self, dir: &str) -> Result<FolderGuard, String> {
        if self.position == 0 || self.position > self.total { return Err(BAD_BATCH.into()); }
        open_folder(Path::new(dir), &self.name)
    }

    pub(crate) fn matches_file(&self, dir: &Path, file: &Path) -> bool {
        file.parent() == Some(dir)
            && file.file_name().is_some_and(|name| name.to_string_lossy().starts_with(&self.prefix()))
            && fs::symlink_metadata(file).is_ok_and(|m| m.is_file() && !redirected(&m))
    }
}

fn redirected(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    { m.file_type().is_symlink() }
}

// Hold both directory handles for the duration of the download. On Windows,
// omitting FILE_SHARE_DELETE prevents replacement while a task is running.
pub(super) struct FolderGuard {
    _base: fs::File,
    _folder: fs::File,
}

fn open_directory(dir: &Path) -> Result<fs::File, String> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        options.access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(dir).map_err(|_| BAD_FOLDER)?;
    let info = fs::symlink_metadata(dir).map_err(|_| BAD_FOLDER)?;
    if !info.is_dir() || redirected(&info) { return Err(BAD_FOLDER.into()); }
    Ok(file)
}

fn open_folder(dir: &Path, name: &str) -> Result<FolderGuard, String> {
    let expected = folder_name(name)?;
    if !dir.is_absolute() || dir.file_name() != Some(expected.as_ref()) {
        return Err(BAD_FOLDER.into());
    }
    let base = dir.parent().ok_or(BAD_FOLDER)?;
    let parent = open_directory(base)?;
    match fs::create_dir(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("创建合集目录失败：{e}")),
    }
    let folder = open_directory(dir)?;
    let full = fs::canonicalize(dir).map_err(|_| BAD_FOLDER)?;
    let root = fs::canonicalize(base).map_err(|_| BAD_FOLDER)?;
    if full.parent() != Some(root.as_path()) ||
        !full.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&expected)) {
        return Err(BAD_FOLDER.into());
    }
    Ok(FolderGuard { _base: parent, _folder: folder })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine, queue::{self, AddRequest}};

    fn batch(name: &str) -> SeasonBatch {
        SeasonBatch {
            name: name.into(),
            total: 150,
            positions: vec![4, 32],
            covers: vec![Some("http://i1.hdslb.com/bfs/archive/sample.jpg".into()),
                Some("https://example.org/cover.jpg".into())],
        }
    }

    #[test]
    fn folder_is_one_safe_component_and_preserves_valid_names() {
        let good = "合集·山海旅行日记";
        assert_eq!(folder_name(good).unwrap(), good);
        assert_eq!(folder_name("  系列: 第一季? ...  ").unwrap(), "系列_ 第一季_");
        for name in [r"..\..\escape", "/root/part", r"C:\archive", "a\0b"] {
            let safe = folder_name(name).unwrap();
            assert_eq!(Path::new(&safe).components().count(), 1);
            assert!(!safe.contains(['/', '\\', ':', '\0']));
        }
        for name in ["", ".", " ... "] { assert!(folder_name(name).is_err()); }
        for name in ["NUL", "Con.txt", "prn .txt", "COM1", "lpt³.mp4", ".video-downloader"] {
            assert_eq!(folder_name(name).unwrap(), format!("_{name}"));
        }
        assert_eq!(folder_name(&"🎬".repeat(80)).unwrap().encode_utf16().count(), 96);
    }

    #[test]
    fn validate_positions_and_preserve_original_numbers() {
        let mut input = batch("示例");
        input.validate(2).unwrap();
        assert_eq!(engine::download_stem("示例", None), "示例");
        assert_eq!(engine::download_stem("示例", Some(&input.entry(0))), "004 - 示例");
        assert_eq!(input.entry(1).prefix(), "032 - ");
        assert_eq!(input.entry(0).cover.as_deref(), Some("https://i1.hdslb.com/bfs/archive/sample.jpg"));
        assert!(input.entry(1).cover.is_none());
        input.total = 1203;
        assert_eq!(input.entry(1).prefix(), "0032 - ");
        for invalid in [vec![0,1], vec![1,1204], vec![1,1], vec![4]] {
            input.positions = invalid;
            assert!(input.validate(2).is_err());
        }
        input.positions = vec![4, 32];
        input.covers.clear();
        assert!(input.validate(2).is_err());
    }

    #[test]
    fn keeps_task_folder_and_number_across_restore_without_changing_preferences() {
        let base = std::env::temp_dir().join(queue::unique_id());
        fs::create_dir(&base).unwrap();
        let child = base.join("示例");
        let make = || AddRequest {
            settings: queue::Settings { output_dir: base.to_string_lossy().into(), ..Default::default() },
            season: Some(batch("示例")), kind: "download".into(), start: true,
            sources: vec!["https://www.bilibili.com/video/BV1234567890".into(), "https://www.bilibili.com/video/BV0987654321".into()],
            titles: None, metadata: None, video_format_id: None, audio_format_id: None,
        };
        let mut state = queue::Snapshot { settings: make().settings, ..Default::default() };
        assert_eq!(make().prepare().unwrap().append_to(&mut state), 2);
        assert_eq!(make().prepare().unwrap().append_to(&mut state), 0);
        let mut loaded: queue::Snapshot = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        queue::restore(&mut loaded);
        assert_eq!(Path::new(&loaded.settings.output_dir), base);
        assert_eq!(Path::new(&loaded.tasks[0].settings.output_dir), child);
        assert_eq!(loaded.tasks[1].season.as_ref().unwrap().position, 32);
        let entry = loaded.tasks[0].season.as_ref().unwrap();
        assert!(entry.open(&loaded.tasks[0].settings.output_dir).is_ok());
        let file = child.join("004 - title.mp4");
        fs::write(&file, b"sample").unwrap();
        assert!(entry.matches_file(&child, &file));
        assert!(!entry.matches_file(&base, &file));
        assert!(!loaded.tasks[1].season.as_ref().unwrap().matches_file(&child, &file));
        fs::remove_file(&file).unwrap();
        fs::remove_dir(&child).unwrap();
        assert!(entry.open(&loaded.tasks[0].settings.output_dir).is_ok());
        fs::remove_dir(&child).unwrap();
        fs::remove_dir(&base).unwrap();
    }

    #[test]
    fn reject_mismatched_retry_target_or_existing_file() {
        let base = std::env::temp_dir().join(queue::unique_id());
        fs::create_dir(&base).unwrap();
        let input = batch("示例");
        assert!(input.entry(0).open(&base.join("wrong").to_string_lossy()).is_err());
        assert!(!base.join("wrong").exists());
        let child = base.join("示例");
        fs::write(&child, b"original").unwrap();
        assert!(input.directory(&base.to_string_lossy()).is_err());
        assert_eq!(fs::read(&child).unwrap(), b"original");
        fs::remove_file(&child).unwrap();
        fs::remove_dir(&base).unwrap();
    }
}
