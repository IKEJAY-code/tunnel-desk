use crate::{
    error::{AppError, AppResult},
    models::{AppConfig, CURRENT_SCHEMA_VERSION},
};
use directories::ProjectDirs;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub struct ConfigStore {
    directory: PathBuf,
    config_path: PathBuf,
}

impl ConfigStore {
    pub fn discover() -> AppResult<Self> {
        let project = ProjectDirs::from("", "", "Tunnel Desk")
            .ok_or_else(|| AppError::Config("app_data_directory_unavailable".into()))?;
        Self::at(project.config_dir())
    }

    pub fn at(directory: impl AsRef<Path>) -> AppResult<Self> {
        let directory = directory.as_ref().to_path_buf();
        fs::create_dir_all(&directory).map_err(|source| AppError::io(&directory, source))?;
        Ok(Self {
            config_path: directory.join("config.json"),
            directory,
        })
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn load(&self) -> AppResult<AppConfig> {
        let backup_path = self.config_path.with_extension("json.bak");
        let path = if self.config_path.exists() {
            &self.config_path
        } else if backup_path.exists() {
            &backup_path
        } else {
            return Ok(AppConfig::default());
        };
        let content = fs::read_to_string(path).map_err(|source| AppError::io(path, source))?;
        let mut config: AppConfig = serde_json::from_str(&content)?;
        migrate_config(&mut config)?;
        Ok(config)
    }

    pub fn save(&self, config: &AppConfig) -> AppResult<()> {
        let mut normalized = config.clone();
        normalized.schema_version = CURRENT_SCHEMA_VERSION;
        let bytes = serde_json::to_vec_pretty(&normalized)?;
        let temp_path = self.config_path.with_extension("json.tmp");
        let backup_path = self.config_path.with_extension("json.bak");

        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&temp_path)
            .map_err(|source| AppError::io(&temp_path, source))?;
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|source| AppError::io(&temp_path, source))?;

        if self.config_path.exists() {
            fs::copy(&self.config_path, &backup_path)
                .map_err(|source| AppError::io(&backup_path, source))?;
            fs::remove_file(&self.config_path)
                .map_err(|source| AppError::io(&self.config_path, source))?;
        }
        if let Err(source) = fs::rename(&temp_path, &self.config_path) {
            if backup_path.exists() {
                let _ = fs::copy(&backup_path, &self.config_path);
            }
            return Err(AppError::io(&self.config_path, source));
        }
        Ok(())
    }
}

fn migrate_config(config: &mut AppConfig) -> AppResult<()> {
    if config.schema_version > CURRENT_SCHEMA_VERSION {
        return Err(AppError::Config(format!(
            "unsupported_schema_version:{}",
            config.schema_version
        )));
    }
    config.schema_version = CURRENT_SCHEMA_VERSION;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::TunnelConfig;
    use tempfile::tempdir;

    #[test]
    fn serializes_and_deserializes_config() {
        let dir = tempdir().expect("temp directory");
        let store = ConfigStore::at(dir.path()).expect("store");
        let mut config = AppConfig::default();
        config.tunnels.push(TunnelConfig::new("中文隧道", "server"));
        store.save(&config).expect("save");
        let loaded = store.load().expect("load");
        assert_eq!(loaded, config);
    }

    #[test]
    fn returns_default_when_file_is_missing() {
        let dir = tempdir().expect("temp directory");
        let store = ConfigStore::at(dir.path()).expect("store");
        assert_eq!(store.load().expect("load"), AppConfig::default());
    }

    #[test]
    fn rejects_future_schema() {
        let dir = tempdir().expect("temp directory");
        fs::write(
            dir.path().join("config.json"),
            r#"{"schemaVersion":99,"tunnels":[],"settings":{"language":"zhCn","theme":"system","closeToTray":true,"silentStart":true,"sshExecutable":null,"maxLogFiles":10,"maxLogFileMb":5}}"#,
        )
        .expect("write");
        let store = ConfigStore::at(dir.path()).expect("store");
        assert!(store.load().is_err());
    }
}
