use crate::{
    error::{AppError, AppResult},
    models::LogEntry,
    redaction::redact_log,
};
use chrono::Local;
use directories::UserDirs;
use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, AtomicU64, Ordering},
};
use uuid::Uuid;

#[derive(Debug)]
pub struct LogStore {
    directory: PathBuf,
    max_file_bytes: AtomicU64,
    max_files: AtomicU32,
}

impl LogStore {
    pub fn new(app_data_directory: &Path, max_file_mb: u32, max_files: u32) -> AppResult<Self> {
        let directory = app_data_directory.join("logs");
        fs::create_dir_all(&directory).map_err(|source| AppError::io(&directory, source))?;
        Ok(Self {
            directory,
            max_file_bytes: AtomicU64::new(u64::from(max_file_mb.max(1)) * 1024 * 1024),
            max_files: AtomicU32::new(max_files.max(1)),
        })
    }

    pub fn set_limits(&self, max_file_mb: u32, max_files: u32) {
        self.max_file_bytes.store(
            u64::from(max_file_mb.max(1)) * 1024 * 1024,
            Ordering::Relaxed,
        );
        self.max_files.store(max_files.max(1), Ordering::Relaxed);
    }

    fn path(&self, tunnel_id: Uuid) -> PathBuf {
        self.directory.join(format!("{tunnel_id}.jsonl"))
    }

    pub fn append(&self, entry: &LogEntry) -> AppResult<LogEntry> {
        let mut sanitized = entry.clone();
        sanitized.message = redact_log(&sanitized.message);
        self.rotate_if_needed(sanitized.tunnel_id)?;
        let path = self.path(sanitized.tunnel_id);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|source| AppError::io(&path, source))?;
        let encoded = serde_json::to_string(&sanitized)?;
        writeln!(file, "{encoded}").map_err(|source| AppError::io(&path, source))?;
        Ok(sanitized)
    }

    pub fn read(&self, tunnel_id: Uuid) -> AppResult<Vec<LogEntry>> {
        let path = self.path(tunnel_id);
        if !path.exists() {
            return Ok(Vec::new());
        }
        let file = fs::File::open(&path).map_err(|source| AppError::io(&path, source))?;
        let mut entries = Vec::new();
        for line in BufReader::new(file).lines() {
            let line = line.map_err(|source| AppError::io(&path, source))?;
            if let Ok(entry) = serde_json::from_str(&line) {
                entries.push(entry);
            }
        }
        Ok(entries)
    }

    pub fn clear(&self, tunnel_id: Uuid) -> AppResult<()> {
        let path = self.path(tunnel_id);
        if path.exists() {
            fs::remove_file(&path).map_err(|source| AppError::io(&path, source))?;
        }
        Ok(())
    }

    pub fn export(&self, tunnel_id: Uuid, display_name: &str) -> AppResult<PathBuf> {
        let destination_dir = UserDirs::new()
            .and_then(|dirs| dirs.download_dir().map(Path::to_path_buf))
            .unwrap_or_else(|| self.directory.clone());
        fs::create_dir_all(&destination_dir)
            .map_err(|source| AppError::io(&destination_dir, source))?;
        let safe_name: String = display_name
            .chars()
            .map(|character| {
                if character.is_alphanumeric() || matches!(character, '-' | '_') {
                    character
                } else {
                    '_'
                }
            })
            .collect();
        let destination = destination_dir.join(format!(
            "TunnelDesk-{}-{}.log",
            safe_name,
            Local::now().format("%Y%m%d-%H%M%S")
        ));
        let entries = self.read(tunnel_id)?;
        let content = entries
            .into_iter()
            .map(|entry| {
                format!(
                    "{} [{:?}] [{}] {}",
                    entry.timestamp.to_rfc3339(),
                    entry.level,
                    entry.category,
                    entry.message
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&destination, content).map_err(|source| AppError::io(&destination, source))?;
        Ok(destination)
    }

    fn rotate_if_needed(&self, tunnel_id: Uuid) -> AppResult<()> {
        let base = self.path(tunnel_id);
        let current_size = fs::metadata(&base).map(|meta| meta.len()).unwrap_or(0);
        if current_size < self.max_file_bytes.load(Ordering::Relaxed) {
            return Ok(());
        }
        let max_files = self.max_files.load(Ordering::Relaxed);

        let oldest = self
            .directory
            .join(format!("{tunnel_id}.{max_files}.jsonl"));
        if oldest.exists() {
            fs::remove_file(&oldest).map_err(|source| AppError::io(&oldest, source))?;
        }
        for index in (1..max_files).rev() {
            let source = self.directory.join(format!("{tunnel_id}.{index}.jsonl"));
            if source.exists() {
                let destination = self
                    .directory
                    .join(format!("{tunnel_id}.{}.jsonl", index + 1));
                fs::rename(&source, &destination)
                    .map_err(|source| AppError::io(&destination, source))?;
            }
        }
        let first = self.directory.join(format!("{tunnel_id}.1.jsonl"));
        fs::rename(&base, &first).map_err(|source| AppError::io(&first, source))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{LogEntry, LogLevel};
    use chrono::Utc;
    use tempfile::tempdir;

    #[test]
    fn stores_only_redacted_log_content() {
        let dir = tempdir().expect("temp directory");
        let store = LogStore::new(dir.path(), 1, 2).expect("store");
        let id = Uuid::new_v4();
        store
            .append(&LogEntry {
                timestamp: Utc::now(),
                tunnel_id: id,
                level: LogLevel::Error,
                category: "ssh".into(),
                message: "password secret-value Permission denied".into(),
                error_code: Some("permission_denied".into()),
            })
            .expect("append");
        let entries = store.read(id).expect("read");
        assert_eq!(entries.len(), 1);
        assert!(!entries[0].message.contains("secret-value"));
        assert!(entries[0].message.contains("Permission denied"));
    }
}
