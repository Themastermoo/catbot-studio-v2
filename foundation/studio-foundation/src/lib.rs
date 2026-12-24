//! Catbot Studio V2 Thin Foundation (`AGPL-3.0-or-later`).
//!
//! Reuses Catbot V2's shared `Apache-2.0` `sql-ledger` and `catbot-connector-sdk` bricks
//! without pulling in `catbot-foundation`. Owns `studio.db` (SQLite WAL) and `studio.lock`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use catbot_connector_sdk::ExpansionManifest;
use chrono::Utc;
use sql_ledger::{SqlLedger, SqlMigration};
use thiserror::Error;

pub const SQL_BLOCK_ID: &str = "studio";

pub fn migrations() -> Vec<SqlMigration> {
    vec![SqlMigration {
        block_id: SQL_BLOCK_ID.into(),
        revision: 1,
        description: "create studio_runs, studio_critiques, and studio_workflow_copies tables".into(),
        sql: "CREATE TABLE IF NOT EXISTS studio_runs (
                  run_id TEXT PRIMARY KEY,
                  brief_title TEXT NOT NULL,
                  max_iterations INTEGER NOT NULL,
                  completed_iterations INTEGER NOT NULL DEFAULT 0,
                  status TEXT NOT NULL,
                  saved_workflow_path TEXT,
                  created_at TEXT NOT NULL,
                  updated_at TEXT NOT NULL
              );
              CREATE TABLE IF NOT EXISTS studio_critiques (
                  id INTEGER PRIMARY KEY AUTOINCREMENT,
                  run_id TEXT NOT NULL REFERENCES studio_runs(run_id) ON DELETE CASCADE,
                  iteration INTEGER NOT NULL,
                  score REAL NOT NULL,
                  passed INTEGER NOT NULL,
                  summary TEXT NOT NULL,
                  recorded_at TEXT NOT NULL
              );
              CREATE TABLE IF NOT EXISTS studio_workflow_copies (
                  copy_id TEXT PRIMARY KEY,
                  source_path TEXT NOT NULL,
                  copy_path TEXT NOT NULL,
                  created_at TEXT NOT NULL
              );"
            .into(),
    }]
}

#[derive(Debug, Error)]
pub enum StudioFoundationError {
    #[error("ledger error: {0}")]
    Ledger(#[from] sql_ledger::LedgerError),
    #[error("manifest error: {0}")]
    Manifest(#[from] catbot_connector_sdk::ManifestError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// Thin Studio V2 host skeleton owning `studio.db` and `studio.lock`.
pub struct StudioFoundation {
    pub data_dir: PathBuf,
    pub ledger: Arc<Mutex<SqlLedger>>,
    pub manifest: ExpansionManifest,
    lock_path: PathBuf,
}

impl StudioFoundation {
    pub fn boot(
        data_dir: PathBuf,
        manifest_toml: &str,
        in_memory: bool,
    ) -> Result<Self, StudioFoundationError> {
        let manifest = ExpansionManifest::parse(manifest_toml)?;
        std::fs::create_dir_all(&data_dir)?;

        let lock_path = data_dir.join("studio.lock");
        std::fs::write(
            &lock_path,
            format!("pid={} booted_at={}\n", std::process::id(), Utc::now().to_rfc3339()),
        )?;

        let mut ledger = if in_memory {
            SqlLedger::open_in_memory()?
        } else {
            SqlLedger::open_with_backup_dir(
                &data_dir.join("studio.db"),
                data_dir.join("backups"),
            )?
        };
        ledger.apply_migrations(&migrations())?;

        Ok(Self {
            data_dir,
            ledger: Arc::new(Mutex::new(ledger)),
            manifest,
            lock_path,
        })
    }

    pub fn lock_path(&self) -> &Path {
        &self.lock_path
    }
}

impl Drop for StudioFoundation {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.lock_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boots_studio_foundation_with_shared_sql_ledger_and_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest = include_str!("../../../expansion.toml");
        let f = StudioFoundation::boot(tmp.path().to_path_buf(), manifest, false).unwrap();
        assert_eq!(f.manifest.id, "studio");
        assert!(f.manifest.capabilities.gpu_lease);
        assert!(f.lock_path().exists());
        assert!(tmp.path().join("studio.db").exists());
        let revs = f.ledger.lock().unwrap().applied_revisions().unwrap();
        assert_eq!(revs.len(), 1);
        assert_eq!(revs[0].block_id, "studio");
    }
}
