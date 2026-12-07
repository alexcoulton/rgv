//! What is remembered of each server opened with **File > Connect to server…**: the command
//! that starts `rgv-serve` there, the folder last looked in, and the files last opened.
//!
//! It is kept in `servers.json` beside the settings file, apart from the settings so that it
//! can be read, edited by hand and copied to another computer on its own. The paths in it are
//! paths on the servers, which can name samples; **Clear recent** in Settings removes the file.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The file's name, in the folder of the settings file.
pub(crate) const FILE_NAME: &str = "servers.json";

/// Servers remembered; the one used longest ago is dropped past this.
const MAXIMUM_SERVERS: usize = 20;
/// Files remembered for one server.
const MAXIMUM_FILES: usize = 500;

/// What a remembered file is opened as.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RememberedKind {
    Reads,
    Reference,
    Track,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct RememberedFile {
    /// The file's path on the server.
    pub(crate) path: String,
    /// What it is opened as when its name does not say, or says otherwise; absent when the
    /// name decides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) kind: Option<RememberedKind>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct RememberedServer {
    /// The server as it is given to `ssh`.
    pub(crate) server: String,
    /// The command that starts `rgv-serve` there; empty for `rgv-serve`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) server_command: String,
    /// The folder last looked in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) folder: String,
    /// The files last opened, in the order they were listed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) files: Vec<RememberedFile>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Document {
    schema_version: u32,
    servers: Vec<RememberedServer>,
}

/// The servers remembered, most recently used first, and the file they are kept in.
#[derive(Debug, Default)]
pub(crate) struct ServerMemory {
    /// Where they are kept; `None` keeps them for this run only.
    path: Option<PathBuf>,
    servers: Vec<RememberedServer>,
    /// The file was there and could not be read as what this writes: it is set aside before
    /// it is written over, so nothing typed into it by hand is lost.
    unreadable: bool,
}

impl ServerMemory {
    /// Reads what is remembered from `path`. A file that is not there is nothing remembered;
    /// one that cannot be read is reported and, when next written, set aside first.
    pub(crate) fn load(path: PathBuf) -> Self {
        let (servers, unreadable) = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Document>(&bytes) {
                Ok(document) => (document.servers, false),
                Err(error) => {
                    tracing::warn!(path = %path.display(), %error, "the remembered servers could not be read");
                    (Vec::new(), true)
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (Vec::new(), false),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "the remembered servers could not be read");
                (Vec::new(), false)
            }
        };
        Self {
            path: Some(path),
            servers,
            unreadable,
        }
    }

    /// The file beside the settings file at `settings_path`.
    pub(crate) fn beside(settings_path: &Path) -> PathBuf {
        settings_path.with_file_name(FILE_NAME)
    }

    pub(crate) fn get(&self, server: &str) -> Option<&RememberedServer> {
        let server = server.trim();
        self.servers.iter().find(|item| item.server == server)
    }

    /// Remembers `entry` as the server used most recently, in place of what was remembered
    /// of it, and writes the file.
    pub(crate) fn remember(&mut self, mut entry: RememberedServer) {
        entry.server = entry.server.trim().to_owned();
        if entry.server.is_empty() {
            return;
        }
        entry.files.truncate(MAXIMUM_FILES);
        self.servers.retain(|item| item.server != entry.server);
        self.servers.insert(0, entry);
        self.servers.truncate(MAXIMUM_SERVERS);
        self.save();
    }

    /// Forgets every server and removes the file.
    pub(crate) fn clear(&mut self) {
        self.servers.clear();
        self.unreadable = false;
        if let Some(path) = &self.path
            && let Err(error) = std::fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(path = %path.display(), %error, "the remembered servers could not be removed");
        }
    }

    fn save(&mut self) {
        let Some(path) = self.path.clone() else {
            return;
        };
        if let Err(error) = self.write(&path) {
            tracing::warn!(path = %path.display(), %error, "the remembered servers could not be written");
        }
    }

    fn write(&mut self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        if std::mem::take(&mut self.unreadable) {
            std::fs::rename(path, path.with_file_name("servers.unreadable.json"))?;
        }
        let text = serde_json::to_string_pretty(&Document {
            schema_version: 1,
            servers: self.servers.clone(),
        })
        .map_err(std::io::Error::other)?;
        // Written whole beside the file and moved over it, so a failed write leaves the old one.
        let partial = path.with_file_name(format!("{FILE_NAME}.partial"));
        std::fs::write(&partial, text + "\n")?;
        std::fs::rename(&partial, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(name: &str, files: &[&str]) -> RememberedServer {
        RememberedServer {
            server: name.to_owned(),
            server_command: String::new(),
            folder: "/data".to_owned(),
            files: files
                .iter()
                .map(|path| RememberedFile {
                    path: (*path).to_owned(),
                    kind: None,
                })
                .collect(),
        }
    }

    #[test]
    fn what_is_remembered_is_read_back_from_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = ServerMemory::beside(&directory.path().join("settings.json"));
        assert_eq!(path, directory.path().join("servers.json"));
        let mut memory = ServerMemory::load(path.clone());
        assert!(memory.get("me@cluster").is_none());
        let mut entry = server("me@cluster", &["/data/a.bam", "/data/genes.gtf.gz"]);
        entry.files[1].kind = Some(RememberedKind::Track);
        entry.server_command = "/opt/rgv/rgv-serve".to_owned();
        memory.remember(entry.clone());
        let read = ServerMemory::load(path.clone());
        assert_eq!(read.get("me@cluster"), Some(&entry));
        // The file is plain enough to edit by hand.
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"schema_version\": 1"), "{text}");
        assert!(text.contains("\"path\": \"/data/a.bam\""), "{text}");
        assert!(text.contains("\"kind\": \"track\""), "{text}");
    }

    #[test]
    fn a_server_used_again_replaces_what_was_remembered_and_comes_first() {
        let directory = tempfile::tempdir().unwrap();
        let mut memory = ServerMemory::load(directory.path().join("servers.json"));
        memory.remember(server("first", &["/a.bam"]));
        memory.remember(server("second", &["/b.bam"]));
        memory.remember(server(" first ", &["/c.bam"]));
        assert_eq!(
            memory
                .servers
                .iter()
                .map(|item| item.server.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert_eq!(memory.get("first").unwrap().files[0].path, "/c.bam");
        for index in 0..MAXIMUM_SERVERS + 5 {
            memory.remember(server(&format!("host{index}"), &[]));
        }
        assert_eq!(memory.servers.len(), MAXIMUM_SERVERS);
        assert!(memory.get("first").is_none());
    }

    #[test]
    fn clearing_forgets_every_server_and_removes_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("servers.json");
        let mut memory = ServerMemory::load(path.clone());
        memory.remember(server("me@cluster", &["/a.bam"]));
        assert!(path.exists());
        memory.clear();
        assert!(!path.exists());
        assert!(memory.get("me@cluster").is_none());
        // Clearing with no file is not an error.
        memory.clear();
    }

    #[test]
    fn a_file_that_cannot_be_read_is_set_aside_and_not_written_over() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("servers.json");
        std::fs::write(&path, "{ not json").unwrap();
        let mut memory = ServerMemory::load(path.clone());
        assert!(memory.get("me@cluster").is_none());
        memory.remember(server("me@cluster", &["/a.bam"]));
        assert_eq!(
            std::fs::read_to_string(directory.path().join("servers.unreadable.json")).unwrap(),
            "{ not json"
        );
        assert!(ServerMemory::load(path).get("me@cluster").is_some());
    }

    #[test]
    fn a_file_written_by_hand_with_fields_missing_is_read() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("servers.json");
        std::fs::write(
            &path,
            r#"{"servers": [{"server": "me@cluster", "files": [{"path": "/a.bam"}]}]}"#,
        )
        .unwrap();
        let memory = ServerMemory::load(path);
        let entry = memory.get("me@cluster").unwrap();
        assert_eq!(entry.files[0].path, "/a.bam");
        assert_eq!(entry.files[0].kind, None);
        assert!(entry.folder.is_empty());
    }
}
