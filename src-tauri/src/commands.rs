//! Tauri IPC commands: the only entry points from the frontend.
//!
//! Every command validates its arguments before touching the database, and
//! every query is parameterized. Commands are deny-by-default and enabled
//! individually in `capabilities/default.json`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use rusqlite::Connection;
use serde::Serialize;
use tauri::State;

use crate::audit::{self, AuditEventDto};
use crate::dashboard::{self, DashboardDto};
use crate::db::{self, MigrationReport};
use crate::demo::{self, DemoLoadReport};
use crate::error::{AppError, AppResult};
use crate::reference::{self, FiscalPeriodDto, ImportBatchDto, OrganizationDto};
use crate::settings;

/// Backend state. When the database cannot be opened or upgraded at launch the
/// app still starts, and every command returns the startup error so the window
/// can explain what happened (instead of the process exiting without a word).
pub struct AppState {
    db: Result<Mutex<Connection>, String>,
    pub db_path: PathBuf,
    pub migration: Option<MigrationReport>,
}

impl AppState {
    pub fn ready(conn: Connection, db_path: PathBuf, migration: MigrationReport) -> AppState {
        AppState {
            db: Ok(Mutex::new(conn)),
            db_path,
            migration: Some(migration),
        }
    }

    pub fn failed(error: &AppError, db_path: PathBuf) -> AppState {
        AppState {
            db: Err(error.to_string()),
            db_path,
            migration: None,
        }
    }

    pub fn conn(&self) -> AppResult<MutexGuard<'_, Connection>> {
        match &self.db {
            Ok(db) => db.lock().map_err(|_| AppError::StateUnavailable),
            Err(message) => Err(AppError::Startup(message.clone())),
        }
    }
}

/// Largest id the frontend can hold exactly (JavaScript `Number.MAX_SAFE_INTEGER`).
pub const MAX_SAFE_ID: i64 = 9_007_199_254_740_991;

pub fn require_id(value: i64, what: &str) -> AppResult<i64> {
    if (1..MAX_SAFE_ID).contains(&value) {
        Ok(value)
    } else {
        Err(AppError::validation(format!(
            "{what} must be a positive id below {MAX_SAFE_ID}"
        )))
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfoDto {
    pub version: &'static str,
    pub database_path: String,
    pub schema_version: i64,
    pub latest_schema_version: i64,
    pub migration: Option<MigrationReport>,
    pub sqlite_version: &'static str,
    /// Recomputed on every call.
    pub audit_chain: audit::ChainReport,
}

#[tauri::command]
pub fn app_info(state: State<'_, AppState>) -> AppResult<AppInfoDto> {
    let conn = state.conn()?;
    Ok(AppInfoDto {
        version: env!("CARGO_PKG_VERSION"),
        database_path: state.db_path.to_string_lossy().into_owned(),
        schema_version: db::current_version(&conn)?,
        latest_schema_version: db::latest_version(),
        migration: state.migration.clone(),
        sqlite_version: rusqlite::version(),
        audit_chain: audit::verify_chain(&conn)?,
    })
}

/// Check an audit checkpoint (`"<event id>:<hash>"`) recorded earlier.
#[tauri::command]
pub fn verify_audit_checkpoint(
    state: State<'_, AppState>,
    checkpoint: String,
) -> AppResult<audit::CheckpointResult> {
    if checkpoint.len() > 100 {
        return Err(AppError::validation("checkpoint is too long"));
    }
    audit::verify_checkpoint(&*state.conn()?, &checkpoint)
}

#[tauri::command]
pub fn list_organizations(state: State<'_, AppState>) -> AppResult<Vec<OrganizationDto>> {
    reference::list_organizations(&*state.conn()?)
}

#[tauri::command]
pub fn list_fiscal_periods(
    state: State<'_, AppState>,
    organization_id: i64,
) -> AppResult<Vec<FiscalPeriodDto>> {
    let organization_id = require_id(organization_id, "organizationId")?;
    reference::list_fiscal_periods(&*state.conn()?, organization_id)
}

#[tauri::command]
pub fn get_dashboard(
    state: State<'_, AppState>,
    organization_id: i64,
    period_id: i64,
) -> AppResult<DashboardDto> {
    let organization_id = require_id(organization_id, "organizationId")?;
    let period_id = require_id(period_id, "periodId")?;
    dashboard::build(&*state.conn()?, organization_id, period_id)
}

#[tauri::command]
pub fn load_demo_data(state: State<'_, AppState>) -> AppResult<DemoLoadReport> {
    let mut conn = state.conn()?;
    demo::load(&mut conn, audit::LOCAL_USER)
}

#[tauri::command]
pub fn list_audit_events(
    state: State<'_, AppState>,
    organization_id: Option<i64>,
    limit: Option<u32>,
) -> AppResult<Vec<AuditEventDto>> {
    let organization_id = organization_id
        .map(|id| require_id(id, "organizationId"))
        .transpose()?;
    let limit = limit.unwrap_or(200).clamp(1, 1000);
    audit::list(&*state.conn()?, organization_id, limit)
}

#[tauri::command]
pub fn list_import_batches(
    state: State<'_, AppState>,
    organization_id: i64,
) -> AppResult<Vec<ImportBatchDto>> {
    let organization_id = require_id(organization_id, "organizationId")?;
    reference::list_import_batches(&*state.conn()?, organization_id)
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> AppResult<BTreeMap<String, String>> {
    settings::get_all(&*state.conn()?)
}

#[tauri::command]
pub fn update_setting(state: State<'_, AppState>, key: String, value: String) -> AppResult<()> {
    if key.len() > 64 || value.len() > 1000 {
        return Err(AppError::validation("setting key or value is too long"));
    }
    settings::update(&mut *state.conn()?, &key, &value)
}
