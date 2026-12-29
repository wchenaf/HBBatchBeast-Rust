//! Folder-based identity for scan summaries and conversion-history records.
//!
//! A video is grouped by its immediate parent folder name (compared case-insensitively).
//! Videos placed directly in a configured source root are left ungrouped (empty key).

use crate::paths::norm_path_key;
use std::path::Path;

/// Immediate parent folder name of `path` (original case), or `None` when it has none.
pub fn folder_name_for(path: &str) -> Option<String> {
    let parent = Path::new(path).parent()?;
    parent
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

/// Returns `(folder_name, "folder")` when the video sits inside a folder below the roots,
/// or `("", "")` when its parent directory is one of `roots` (video directly in a source root).
pub fn folder_key_for(path: &str, roots: &[String]) -> (String, &'static str) {
    let parent = match Path::new(path).parent() {
        Some(p) => p,
        None => return (String::new(), ""),
    };
    let parent_key = norm_path_key(&parent.to_string_lossy());
    if roots.iter().any(|r| {
        let root_key = norm_path_key(r);
        !root_key.is_empty() && root_key == parent_key
    }) {
        return (String::new(), "");
    }
    match folder_name_for(path) {
        Some(name) => (name, "folder"),
        None => (String::new(), ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots() -> Vec<String> {
        vec![r"D:\Videos".to_string(), r"E:\More\".to_string()]
    }

    #[test]
    fn folder_name_returns_immediate_parent() {
        assert_eq!(folder_name_for(r"D:\Videos\MovieA\a.mp4").as_deref(), Some("MovieA"));
        assert_eq!(folder_name_for(r"D:\Videos\MovieA\Sub\a.mp4").as_deref(), Some("Sub"));
        assert_eq!(folder_name_for(r"D:\Videos\a.mp4").as_deref(), Some("Videos"));
        assert_eq!(folder_name_for("a.mp4"), None);
    }

    #[test]
    fn videos_directly_in_a_root_are_ungrouped() {
        assert_eq!(folder_key_for(r"D:\Videos\a.mp4", &roots()), (String::new(), ""));
        // matching ignores case, slash direction and trailing backslashes
        assert_eq!(folder_key_for(r"d:/videos/a.mp4", &roots()), (String::new(), ""));
        assert_eq!(folder_key_for(r"E:\More\a.mp4", &roots()), (String::new(), ""));
    }

    #[test]
    fn videos_inside_subfolders_use_the_folder_name() {
        assert_eq!(folder_key_for(r"D:\Videos\MovieA\a.mp4", &roots()), ("MovieA".to_string(), "folder"));
        assert_eq!(folder_key_for(r"D:\Videos\MovieA\Sub\a.mp4", &roots()), ("Sub".to_string(), "folder"));
        // not under any configured root: still grouped by parent folder name
        assert_eq!(folder_key_for(r"F:\Other\Clip\a.mp4", &roots()), ("Clip".to_string(), "folder"));
    }
}
