//! Read access to organizations, fiscal periods, and import batches.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizationDto {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub base_currency: String,
    pub fiscal_year_start_month: i64,
    pub is_synthetic: bool,
}

pub fn list_organizations(conn: &Connection) -> AppResult<Vec<OrganizationDto>> {
    let mut stmt = conn.prepare(
        "SELECT id, code, name, base_currency, fiscal_year_start_month, is_synthetic
         FROM organizations ORDER BY name",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(OrganizationDto {
            id: r.get(0)?,
            code: r.get(1)?,
            name: r.get(2)?,
            base_currency: r.get(3)?,
            fiscal_year_start_month: r.get(4)?,
            is_synthetic: r.get::<_, i64>(5)? == 1,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn get_organization(conn: &Connection, organization_id: i64) -> AppResult<OrganizationDto> {
    list_organizations(conn)?
        .into_iter()
        .find(|o| o.id == organization_id)
        .ok_or_else(|| AppError::NotFound("organization".into()))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FiscalPeriodDto {
    pub id: i64,
    pub fiscal_year: i64,
    pub period_number: i64,
    pub name: String,
    pub start_date: String,
    pub end_date: String,
    pub status: String,
    /// A locked period is closed permanently.
    pub locked: bool,
    pub posted_entry_count: i64,
}

pub fn list_fiscal_periods(
    conn: &Connection,
    organization_id: i64,
) -> AppResult<Vec<FiscalPeriodDto>> {
    get_organization(conn, organization_id)?;
    let mut stmt = conn.prepare(
        "SELECT p.id, p.fiscal_year, p.period_number, p.name, p.start_date, p.end_date, p.status,
                p.locked_at IS NOT NULL,
                (SELECT count(*) FROM journal_entries e
                 WHERE e.fiscal_period_id = p.id AND e.status = 'posted')
         FROM fiscal_periods p
         WHERE p.organization_id = ?1
         ORDER BY p.fiscal_year, p.period_number",
    )?;
    let rows = stmt.query_map(params![organization_id], |r| {
        Ok(FiscalPeriodDto {
            id: r.get(0)?,
            fiscal_year: r.get(1)?,
            period_number: r.get(2)?,
            name: r.get(3)?,
            start_date: r.get(4)?,
            end_date: r.get(5)?,
            status: r.get(6)?,
            locked: r.get(7)?,
            posted_entry_count: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn get_fiscal_period(
    conn: &Connection,
    organization_id: i64,
    period_id: i64,
) -> AppResult<FiscalPeriodDto> {
    list_fiscal_periods(conn, organization_id)?
        .into_iter()
        .find(|p| p.id == period_id)
        .ok_or_else(|| AppError::NotFound("fiscal period for this organization".into()))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportBatchDto {
    pub id: i64,
    pub original_filename: String,
    pub source_type: String,
    pub status: String,
    pub row_count: i64,
    pub error_count: i64,
    pub created_at: String,
}

pub fn list_import_batches(
    conn: &Connection,
    organization_id: i64,
) -> AppResult<Vec<ImportBatchDto>> {
    get_organization(conn, organization_id)?;
    let mut stmt = conn.prepare(
        "SELECT b.id, f.original_filename, b.source_type, b.status, b.row_count, b.error_count, b.created_at
         FROM import_batches b
         JOIN imported_files f ON f.id = b.imported_file_id AND f.organization_id = b.organization_id
         WHERE b.organization_id = ?1
         ORDER BY b.id DESC",
    )?;
    let rows = stmt.query_map(params![organization_id], |r| {
        Ok(ImportBatchDto {
            id: r.get(0)?,
            original_filename: r.get(1)?,
            source_type: r.get(2)?,
            status: r.get(3)?,
            row_count: r.get(4)?,
            error_count: r.get(5)?,
            created_at: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn organization_id_by_code(conn: &Connection, code: &str) -> AppResult<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT id FROM organizations WHERE code = ?1",
            params![code],
            |r| r.get(0),
        )
        .optional()?)
}
