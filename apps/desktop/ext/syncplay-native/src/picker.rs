const VIDEO_EXTENSIONS: [&str; 20] = [
    "mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts", "mts",
    "vob", "rm", "rmvb", "3gp", "ogv", "divx", "asf",
];
const AUDIO_EXTENSIONS: [&str; 11] = [
    "mp3", "flac", "aac", "ogg", "oga", "opus", "wav", "wma", "m4a", "aiff", "ape",
];

fn add_file_starting_directory(
    recent_directory: Option<&str>,
    saved_directory: Option<&str>,
    media_directories: &[String],
) -> Option<String> {
    recent_directory
        .or(saved_directory)
        .filter(|dir| media_directories.iter().any(|d| is_path_inside(dir, d)))
        .map(str::to_string)
        .or_else(|| media_directories.first().cloned())
}

fn normalize_path(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

fn is_path_inside(path: &str, directory: &str) -> bool {
    let path = normalize_path(path);
    let directory = normalize_path(directory);
    path == directory || path.starts_with(&format!("{directory}/"))
}

pub fn parent_directory(path: &str) -> Option<String> {
    let normalized = path.replace('\\', "/");
    let ix = normalized.rfind('/')?;
    (ix > 0).then(|| path[..ix].to_string())
}

pub async fn choose(
    cfg: &syncplay_core::config::settings::PlayerConfig,
) -> Result<Vec<std::path::PathBuf>, String> {
    let dirs = &cfg.media_directories;
    let Some(start) = add_file_starting_directory(None, cfg.last_add_directory.as_deref(), dirs)
    else {
        return Err("playlist.set_dirs_first".into());
    };
    let files = rfd::AsyncFileDialog::new()
        .set_directory(start)
        .add_filter("Video", &VIDEO_EXTENSIONS)
        .add_filter("Audio", &AUDIO_EXTENSIONS)
        .add_filter("All", &["*"])
        .pick_files()
        .await
        .unwrap_or_default();
    let paths = files
        .into_iter()
        .map(|f| f.path().to_owned())
        .collect::<Vec<_>>();
    if paths
        .iter()
        .any(|p| !dirs.iter().any(|d| is_path_inside(&p.to_string_lossy(), d)))
    {
        return Err("playlist.file_outside_dirs".into());
    }
    Ok(paths)
}
#[cfg(test)]
mod tests {
    use super::add_file_starting_directory;

    fn directories() -> Vec<String> {
        vec!["/media/first".to_string(), "/media/second".to_string()]
    }

    #[test]
    fn add_file_picker_uses_saved_directory_after_restart() {
        assert_eq!(
            add_file_starting_directory(None, Some("/media/second/show"), &directories())
                .as_deref(),
            Some("/media/second/show")
        );
    }

    #[test]
    fn add_file_picker_prefers_recent_directory_over_saved() {
        assert_eq!(
            add_file_starting_directory(
                Some("/media/first/movies"),
                Some("/media/second/show"),
                &directories(),
            )
            .as_deref(),
            Some("/media/first/movies")
        );
    }

    #[test]
    fn add_file_picker_falls_back_when_saved_directory_was_removed() {
        assert_eq!(
            add_file_starting_directory(None, Some("/removed/show"), &directories()).as_deref(),
            Some("/media/first")
        );
    }
}
