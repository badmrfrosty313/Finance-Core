//! General-ledger writes: draft creation, validation, and posting.
//!
//! Balance rules are checked here first (clear errors) and enforced again by
//! database triggers (no writer can bypass them). See migration 0002.

use rusqlite::{params, Connection};

use crate::audit::{self, NewEvent};
use crate::db;
use crate::error::{AppError, AppResult};
use crate::money::{Currency, Money, MoneyError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Debit,
    Credit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Manual,
    Imported,
    Normalized,
    Derived,
    Synthetic,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Manual => "manual",
            Origin::Imported => "imported",
            Origin::Normalized => "normalized",
            Origin::Derived => "derived",
            Origin::Synthetic => "synthetic",
        }
    }
}

#[derive(Debug, Clone)]
pub struct NewLine {
    pub account_id: i64,
    pub side: Side,
    pub amount: Money,
    pub department_id: Option<i64>,
    pub fund_id: Option<i64>,
    pub project_id: Option<i64>,
    pub vendor_id: Option<i64>,
    pub memo: Option<String>,
}

impl NewLine {
    pub fn new(account_id: i64, side: Side, amount: Money) -> NewLine {
        NewLine {
            account_id,
            side,
            amount,
            department_id: None,
            fund_id: None,
            project_id: None,
            vendor_id: None,
            memo: None,
        }
    }

    pub fn department(mut self, id: i64) -> NewLine {
        self.department_id = Some(id);
        self
    }

    pub fn fund(mut self, id: i64) -> NewLine {
        self.fund_id = Some(id);
        self
    }

    pub fn project(mut self, id: i64) -> NewLine {
        self.project_id = Some(id);
        self
    }

    pub fn vendor(mut self, id: i64) -> NewLine {
        self.vendor_id = Some(id);
        self
    }
}

#[derive(Debug, Clone)]
pub struct NewEntry {
    pub fiscal_period_id: i64,
    pub entry_date: String,
    pub description: String,
    pub origin: Origin,
    pub lines: Vec<NewLine>,
}

fn is_iso_date(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

/// Validate an entry against the posting rules without touching the database.
pub fn validate(entry: &NewEntry, base_currency: Currency) -> AppResult<()> {
    let description = entry.description.trim();
    if description.is_empty() || description.chars().count() > 500 {
        return Err(AppError::validation(
            "description is required (maximum 500 characters)",
        ));
    }
    if !is_iso_date(&entry.entry_date) {
        return Err(AppError::validation("entry date must be YYYY-MM-DD"));
    }
    if entry.lines.len() < 2 {
        return Err(AppError::validation(
            "a journal entry needs at least two lines",
        ));
    }
    let mut debits = Money::zero(base_currency);
    let mut credits = Money::zero(base_currency);
    for (index, line) in entry.lines.iter().enumerate() {
        if line.amount.currency() != base_currency {
            return Err(MoneyError::CurrencyMismatch {
                left: base_currency,
                right: line.amount.currency(),
            }
            .into());
        }
        if !line.amount.is_positive() {
            return Err(AppError::validation(format!(
                "line {} amount must be greater than zero",
                index + 1
            )));
        }
        match line.side {
            Side::Debit => debits = debits.checked_add(line.amount)?,
            Side::Credit => credits = credits.checked_add(line.amount)?,
        }
    }
    if debits != credits {
        return Err(AppError::validation(format!(
            "journal entry is unbalanced: debits {debits} != credits {credits} {base_currency}"
        )));
    }
    Ok(())
}

pub fn organization_currency(conn: &Connection, organization_id: i64) -> AppResult<Currency> {
    let code: String = conn
        .query_row(
            "SELECT base_currency FROM organizations WHERE id = ?1",
            params![organization_id],
            |r| r.get(0),
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => AppError::NotFound("organization".into()),
            other => other.into(),
        })?;
    Ok(Currency::from_code(&code)?)
}

/// Insert a validated draft entry and its lines. Returns the entry id.
pub fn create_draft(conn: &Connection, organization_id: i64, entry: &NewEntry) -> AppResult<i64> {
    let currency = organization_currency(conn, organization_id)?;
    validate(entry, currency)?;
    let sequence: i64 = conn.query_row(
        "SELECT count(*) + 1 FROM journal_entries WHERE organization_id = ?1",
        params![organization_id],
        |r| r.get(0),
    )?;
    let created_at = db::now(conn)?;
    conn.execute(
        "INSERT INTO journal_entries
            (organization_id, fiscal_period_id, entry_number, entry_date, description, status, origin, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'draft', ?6, ?7)",
        params![
            organization_id,
            entry.fiscal_period_id,
            format!("JE-{sequence:06}"),
            entry.entry_date,
            entry.description.trim(),
            entry.origin.as_str(),
            created_at
        ],
    )?;
    let entry_id = conn.last_insert_rowid();
    let mut stmt = conn.prepare_cached(
        "INSERT INTO journal_lines
            (organization_id, journal_entry_id, line_number, account_id, department_id, fund_id,
             project_id, vendor_id, debit_minor, credit_minor, currency_code, memo)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?;
    for (index, line) in entry.lines.iter().enumerate() {
        let (debit, credit) = match line.side {
            Side::Debit => (line.amount.minor(), 0),
            Side::Credit => (0, line.amount.minor()),
        };
        stmt.execute(params![
            organization_id,
            entry_id,
            i64::try_from(index + 1).unwrap_or(i64::MAX),
            line.account_id,
            line.department_id,
            line.fund_id,
            line.project_id,
            line.vendor_id,
            debit,
            credit,
            line.amount.currency().code(),
            line.memo
        ])?;
    }
    Ok(entry_id)
}

/// Post a draft entry. The database re-checks balance, period, and currency.
pub fn post(conn: &Connection, organization_id: i64, entry_id: i64, actor: &str) -> AppResult<()> {
    let posted_at = db::now(conn)?;
    let changed = conn.execute(
        "UPDATE journal_entries SET status = 'posted', posted_at = ?1
         WHERE id = ?2 AND organization_id = ?3 AND status = 'draft'",
        params![posted_at, entry_id, organization_id],
    )?;
    if changed == 0 {
        return Err(AppError::NotFound(format!(
            "draft journal entry {entry_id} for this organization"
        )));
    }
    audit::record(
        conn,
        NewEvent {
            organization_id: Some(organization_id),
            actor,
            action: "journal_entry.posted",
            entity_type: Some("journal_entry"),
            entity_id: Some(entry_id),
            detail: serde_json::json!({}),
        },
    )?;
    Ok(())
}

/// Create and post in one step. Callers should hold a transaction.
pub fn create_and_post(
    conn: &Connection,
    organization_id: i64,
    entry: &NewEntry,
    actor: &str,
) -> AppResult<i64> {
    let id = create_draft(conn, organization_id, entry)?;
    post(conn, organization_id, id, actor)?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(minor: i64) -> Money {
        Money::from_minor(minor, Currency::USD)
    }

    fn entry(lines: Vec<NewLine>) -> NewEntry {
        NewEntry {
            fiscal_period_id: 1,
            entry_date: "2025-07-01".into(),
            description: "Test".into(),
            origin: Origin::Manual,
            lines,
        }
    }

    #[test]
    fn balanced_entry_validates() {
        let e = entry(vec![
            NewLine::new(1, Side::Debit, usd(10_000)),
            NewLine::new(2, Side::Credit, usd(6_000)),
            NewLine::new(3, Side::Credit, usd(4_000)),
        ]);
        assert!(validate(&e, Currency::USD).is_ok());
    }

    #[test]
    fn rejects_unbalanced_single_line_zero_and_foreign_currency() {
        let unbalanced = entry(vec![
            NewLine::new(1, Side::Debit, usd(10_000)),
            NewLine::new(2, Side::Credit, usd(9_999)),
        ]);
        assert!(validate(&unbalanced, Currency::USD)
            .unwrap_err()
            .to_string()
            .contains("unbalanced"));
        assert!(validate(
            &entry(vec![NewLine::new(1, Side::Debit, usd(1))]),
            Currency::USD
        )
        .is_err());
        let zero = entry(vec![
            NewLine::new(1, Side::Debit, usd(0)),
            NewLine::new(2, Side::Credit, usd(0)),
        ]);
        assert!(validate(&zero, Currency::USD).is_err());
        let negative = entry(vec![
            NewLine::new(1, Side::Debit, usd(-5)),
            NewLine::new(2, Side::Credit, usd(-5)),
        ]);
        assert!(validate(&negative, Currency::USD).is_err());
        let eur = Currency::from_code("EUR").unwrap();
        let mixed = entry(vec![
            NewLine::new(1, Side::Debit, Money::from_minor(100, eur)),
            NewLine::new(2, Side::Credit, Money::from_minor(100, eur)),
        ]);
        assert!(matches!(
            validate(&mixed, Currency::USD),
            Err(AppError::Money(MoneyError::CurrencyMismatch { .. }))
        ));
    }

    #[test]
    fn rejects_bad_dates_and_descriptions() {
        let mut e = entry(vec![
            NewLine::new(1, Side::Debit, usd(1)),
            NewLine::new(2, Side::Credit, usd(1)),
        ]);
        e.entry_date = "07/01/2025".into();
        assert!(validate(&e, Currency::USD).is_err());
        e.entry_date = "2025-07-01".into();
        e.description = "   ".into();
        assert!(validate(&e, Currency::USD).is_err());
    }
}
