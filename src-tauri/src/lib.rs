//! FinanceCore desktop backend.
//!
//! Module map:
//! * [`money`]     exact monetary arithmetic, currency and rounding policy
//! * [`db`]        SQLite connection setup and versioned migrations
//! * [`calendar`]  strict Gregorian ISO-8601 dates
//! * [`ledger`]    journal entry validation, posting and reversal
//! * [`periods`]   fiscal period lifecycle (close, reopen, lock)
//! * [`budget`]    budget version lifecycle (adopt, archive)
//! * [`dashboard`] calculated dashboard metrics
//! * [`demo`]      synthetic demonstration organizations
//! * [`audit`]     append-only audit trail
//! * [`settings`]  allow-listed application settings
//! * [`reference`] read access to organizations, periods, imports
//! * [`commands`]  Tauri IPC boundary

pub mod audit;
pub mod budget;
pub mod calendar;
pub mod commands;
pub mod content_seal;
pub mod dashboard;
pub mod db;
pub mod demo;
pub mod error;
pub mod ledger;
pub mod money;
pub mod periods;
pub mod reference;
pub mod settings;

use std::path::PathBuf;
use tauri::Manager;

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

/// Open and upgrade the database. Never fails the app: a failure becomes an
/// error state that every command reports (see [`AppState`]). The upgrade and
/// its audit event are recorded atomically by [`db::migrate_with`].
fn initialize(app: &tauri::App) -> AppState {
    let db_path = match database_path(app) {
        Ok(path) => path,
        Err(err) => return AppState::failed(&err, PathBuf::from(DB_FILE_NAME)),
    };
    match db::open_and_migrate(&db_path) {
        Ok((conn, migration)) => AppState::ready(conn, db_path, migration),
        Err(err) => AppState::failed(&err, db_path),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            app.manage(initialize(app));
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
            commands::verify_audit_checkpoint,
        ])
        .run(tauri::generate_context!())
        .expect("error while running FinanceCore");
}
