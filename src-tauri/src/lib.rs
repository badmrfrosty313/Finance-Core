//! FinanceCore desktop backend.
//!
//! Module map:
//! * [`money`]     exact monetary arithmetic, currency and rounding policy
//! * [`db`]        SQLite connection setup and versioned migrations
//! * [`ledger`]    journal entry validation and posting
//! * [`dashboard`] calculated dashboard metrics
//! * [`demo`]      synthetic demonstration organizations
//! * [`audit`]     append-only audit trail
//! * [`settings`]  allow-listed application settings
//! * [`reference`] read access to organizations, periods, imports
//! * [`commands`]  Tauri IPC boundary

pub mod audit;
pub mod commands;
pub mod dashboard;
pub mod db;
pub mod demo;
pub mod error;
pub mod ledger;
pub mod money;
pub mod reference;
pub mod settings;

use std::path::PathBuf;
use std::sync::Mutex;

use tauri::Manager;

use crate::audit::NewEvent;
use crate::commands::AppState;
use crate::error::AppResult;

const DB_FILE_NAME: &str = "financecore.sqlite3";

/// Database location: `FINANCECORE_DB_PATH` if set, else the OS app-data directory.
fn database_path(app: &tauri::App) -> AppResult<PathBuf> {
    if let Some(custom) = std::env::var_os("FINANCECORE_DB_PATH").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(custom));
    }
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(dir.join(DB_FILE_NAME))
}

fn initialize(app: &tauri::App) -> AppResult<AppState> {
    let db_path = database_path(app)?;
    let (conn, migration) = db::open_and_migrate(&db_path)?;
    if !migration.applied.is_empty() {
        audit::record(
            &conn,
            NewEvent {
                organization_id: None,
                actor: audit::SYSTEM,
                action: "database.migrated",
                entity_type: Some("database"),
                entity_id: None,
                detail: serde_json::json!({
                    "fromVersion": migration.from_version,
                    "toVersion": migration.to_version,
                    "applied": migration.applied,
                    "backupCreated": migration.backup_path.is_some(),
                }),
            },
        )?;
    }
    Ok(AppState {
        db: Mutex::new(conn),
        db_path,
        migration,
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let state = initialize(app).map_err(|e| Box::new(e) as Box<dyn std::error::Error>)?;
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::list_organizations,
            commands::list_fiscal_periods,
            commands::get_dashboard,
            commands::load_demo_data,
            commands::list_audit_events,
            commands::list_import_batches,
            commands::get_settings,
            commands::update_setting,
        ])
        .run(tauri::generate_context!())
        .expect("error while running FinanceCore");
}
