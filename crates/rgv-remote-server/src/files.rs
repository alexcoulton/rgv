//! The server's view of its own file system: paths from the wire, directory listings and the
//! home directory.

use std::{
    io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use rgv_remote_protocol::message::{DirectoryEntry, EntryKind, ErrorKind, ServerPath, WireError};

/// Most entries one directory listing returns.
const MAXIMUM_DIRECTORY_ENTRIES: usize = 100_000;

/// A path from the wire as a path on this machine. Must be absolute.
pub(crate) fn local_path(path: &ServerPath) -> Result<PathBuf, WireError> {
    #[cfg(unix)]
    let local = {
        use std::os::unix::ffi::OsStrExt as _;
        PathBuf::from(std::ffi::OsStr::from_bytes(&path.0))
    };
    #[cfg(not(unix))]
    let local = PathBuf::from(String::from_utf8_lossy(&path.0).into_owned());
    if path.0.contains(&0) || !local.is_absolute() {
        return Err(WireError::new(
            ErrorKind::BadRequest,
            format!("{} is not an absolute path", path.display()),
        ));
    }
    Ok(local)
}

fn server_path(path: &Path) -> ServerPath {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        ServerPath(path.as_os_str().as_bytes().to_vec())
    }
    #[cfg(not(unix))]
    {
        ServerPath(path.to_string_lossy().into_owned().into_bytes())
    }
}

pub(crate) fn is_url(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.contains("://")
}

fn io_error(path: &Path, error: &io::Error) -> WireError {
    let kind = match error.kind() {
        io::ErrorKind::NotFound => ErrorKind::NotFound,
        io::ErrorKind::PermissionDenied => ErrorKind::PermissionDenied,
        _ => ErrorKind::Other,
    };
    WireError::new(kind, format!("{}: {error}", path.display()))
}

fn entry(name: ServerPath, path: &Path) -> DirectoryEntry {
    // Follows symbolic links, so a link to a BAM looks like the BAM.
    let metadata = std::fs::metadata(path);
    let (kind, size, modified) = match &metadata {
        Ok(metadata) => (
            if metadata.is_dir() {
                EntryKind::Directory
            } else if metadata.is_file() {
                EntryKind::File
            } else {
                EntryKind::Other
            },
            metadata.len(),
            metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .and_then(|age| i64::try_from(age.as_secs()).ok()),
        ),
        Err(_) => (EntryKind::Other, 0, None),
    };
    DirectoryEntry {
        name,
        kind,
        size,
        modified,
    }
}

pub(crate) fn stat(path: &ServerPath) -> Result<DirectoryEntry, WireError> {
    let local = local_path(path)?;
    std::fs::metadata(&local).map_err(|error| io_error(&local, &error))?;
    Ok(entry(path.clone(), &local))
}

/// The entries of a directory: directories first, then by name.
pub(crate) fn list_directory(path: &ServerPath) -> Result<Vec<DirectoryEntry>, WireError> {
    let local = local_path(path)?;
    let mut entries = Vec::new();
    for item in std::fs::read_dir(&local).map_err(|error| io_error(&local, &error))? {
        let item = item.map_err(|error| io_error(&local, &error))?;
        if entries.len() >= MAXIMUM_DIRECTORY_ENTRIES {
            return Err(WireError::new(
                ErrorKind::Limit,
                format!(
                    "{} holds more than {MAXIMUM_DIRECTORY_ENTRIES} entries",
                    local.display()
                ),
            ));
        }
        let name = server_path(Path::new(&item.file_name()));
        entries.push(entry(name, &item.path()));
    }
    entries.sort_by(|left, right| {
        (left.kind != EntryKind::Directory, &left.name.0)
            .cmp(&(right.kind != EntryKind::Directory, &right.name.0))
    });
    Ok(entries)
}

pub(crate) fn home() -> Result<ServerPath, WireError> {
    std::env::home_dir()
        .map(|home| server_path(&home))
        .ok_or_else(|| WireError::new(ErrorKind::NotFound, "the server has no home directory"))
}

pub(crate) fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .or_else(|| {
            // Systems without /proc (macOS, the BSDs).
            std::process::Command::new("uname")
                .arg("-n")
                .output()
                .ok()
                .filter(|output| output.status.success())
                .and_then(|output| String::from_utf8(output.stdout).ok())
        })
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_absolute_paths_without_nul_are_accepted() {
        assert!(local_path(&ServerPath::from("relative/a.bam")).is_err());
        assert!(local_path(&ServerPath(b"/a\0b".to_vec())).is_err());
        #[cfg(unix)]
        assert_eq!(
            local_path(&ServerPath::from("/data/a.bam")).unwrap(),
            PathBuf::from("/data/a.bam")
        );
    }

    #[cfg(unix)]
    #[test]
    fn listings_put_directories_first_and_report_sizes() {
        let directory = tempfile_directory();
        std::fs::create_dir(directory.join("z-folder")).unwrap();
        std::fs::write(directory.join("a.bam"), b"12345").unwrap();
        let entries = list_directory(&server_path(&directory)).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, ServerPath::from("z-folder"));
        assert_eq!(entries[0].kind, EntryKind::Directory);
        assert_eq!(entries[1].name, ServerPath::from("a.bam"));
        assert_eq!(entries[1].size, 5);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(unix)]
    fn tempfile_directory() -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "rgv-serve-files-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        directory
    }
}
