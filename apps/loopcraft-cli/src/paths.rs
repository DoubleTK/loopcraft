//! Where an output path ends up, so that no output replaces an input or another output.

use std::path::{Path, PathBuf};

/// Where `file.save` writes `path`: it adds the project extension to a path that has none.
/// `None` for what that addition would land somewhere else for (an empty path, a folder, a path
/// ending in a separator, which `file.save` would extend a second time).
pub(crate) fn save_path(path: &Path) -> Option<PathBuf> {
    let text = path.as_os_str().to_string_lossy();
    if text.is_empty() || text.ends_with(['/', '\\']) {
        return None;
    }
    let mut full = path.as_os_str().to_owned();
    if path.extension().is_none() {
        full.push(".");
        full.push(loopcraft_engine::PROJECT_EXTENSION);
    }
    let full = PathBuf::from(full);
    // What `file.save` will do with the path given to it must be a no-op.
    (full.extension().is_some() && !full.is_dir()).then_some(full)
}

/// Whether writing to one path would write to the other: for files that exist, by what they are on
/// disk (links of either kind included); else by where writing to the path ends up, with case
/// ignored where file systems usually do.
pub(crate) fn same_target(a: &Path, b: &Path) -> bool {
    // (Only regular files are opened to compare: opening a pipe waits for its other end.)
    let is_file = |p: &Path| std::fs::metadata(p).is_ok_and(|meta| meta.is_file());
    if is_file(a) && is_file(b) && same_file::is_same_file(a, b).unwrap_or(false) {
        return true;
    }
    let end = |p: &Path| {
        let full = resolve(&std::path::absolute(p).unwrap_or_else(|_| p.into()), 40);
        if cfg!(any(windows, target_os = "macos")) { full.to_string_lossy().to_lowercase().into() } else { full }
    };
    end(a) == end(b)
}

/// The absolute `path` with its links followed (at most `links` of them where they lead nowhere),
/// also when what it names, or what a link in it points to, is not there yet.
fn resolve(path: &Path, links: usize) -> PathBuf {
    if let Ok(full) = std::fs::canonicalize(path) {
        return full;
    }
    let Some(parent) = path.parent() else { return path.to_path_buf() };
    let Some(name) = path.file_name() else {
        // The path ends in `..`.
        let mut folder = resolve(parent, links);
        folder.pop();
        return folder;
    };
    match std::fs::read_link(path) {
        Ok(target) if links > 0 => resolve(&resolve(parent, links - 1).join(target), links - 1),
        _ => resolve(parent, links).join(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_paths_land_where_they_are_checked() {
        let song = format!("song.{}", loopcraft_engine::PROJECT_EXTENSION);
        assert_eq!(save_path(Path::new("song")), Some(PathBuf::from(&song)));
        assert_eq!(save_path(Path::new(&song)), Some(PathBuf::from(&song)));
        for bad in ["", "output/", "output\\"] {
            assert_eq!(save_path(Path::new(bad)), None, "{bad:?}");
        }
    }
}
