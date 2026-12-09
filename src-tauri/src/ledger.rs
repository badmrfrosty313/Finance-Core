//! General-ledger writes: draft creation, validation, posting and reversal.
//!
//! Rules are checked here first (clear errors) and enforced again by database
//! triggers (migrations 0002 and 0003), which hold for every writer.
//!
//! Every write takes a `&Transaction`, so a multi-statement ledger write cannot
//! run outside a transaction. Posting writes its audit event through a trigger
//! in the same SQL statement, so a posted entry always has its audit record.

use rusqlite::{params, Connection, OptionalExtension, Transaction};

use crate::calendar::Date;
use crate::db;
use crate::error::{AppError, AppResult};
use crate::money::{Currency, Money, MoneyError};

/// Largest amount a single journal line may carry, in minor units
/// (10^15: ten trillion dollars). Matches migration 0003.
pub const MAX_LINE_MINOR: i64 = 1_000_000_000_000_000;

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

/// Validate an entry against the posting rules without touching the database.
pub fn validate(entry: &NewEntry, base_currency: Currency) -> AppResult<()> {
    let description = entry.description.trim();
    if description.is_empty() || description.chars().count() > 500 {
        return Err(AppError::validation(
            "description is required (maximum 500 characters)",
        ));
    }
    Date::parse(&entry.entry_date)?;
    if entry.lines.len() < 2 {
        return Err(AppError::validation(
            "a journal entry needs at least two lines",
        ));
    }
    let ceiling = Money::from_minor(MAX_LINE_MINOR, base_currency);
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
        if line.amount.minor() > ceiling.minor() {
            return Err(AppError::validation(format!(
                "line {} amount {} exceeds the maximum of {ceiling} {base_currency} per line",
                index + 1,
                line.amount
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
    // The database sums an entry's lines in 64 bits when posting; an entry
    // whose total does not fit is refused here with a clear message.
    debits.to_storage_minor().map_err(|_| {
        AppError::validation("journal entry total is too large to post as one entry")
    })?;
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

/// The period must belong to the organization, be open, and contain the date.
fn check_period(
    conn: &Connection,
    organization_id: i64,
    period_id: i64,
    date: &str,
) -> AppResult<()> {
    let row: Option<(String, String, String, Option<String>)> = conn
        .query_row(
            "SELECT start_date, end_date, status, locked_at FROM fiscal_periods
             WHERE id = ?1 AND organization_id = ?2",
            params![period_id, organization_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((start, end, status, locked_at)) = row else {
        return Err(AppError::NotFound(format!(
            "fiscal period {period_id} for this organization"
        )));
    };
    if status != "open" || locked_at.is_some() {
        return Err(AppError::validation(
            "the fiscal period is closed; reopen it before recording entries",
        ));
    }
    if date < start.as_str() || date > end.as_str() {
        return Err(AppError::validation(format!(
            "entry date {date} is outside the fiscal period ({start} to {end})"
        )));
    }
    Ok(())
}

/// Next entry number for the organization. The counter only moves forward
/// (enforced by the database), so a number is never reused.
fn next_entry_number(tx: &Transaction<'_>, organization_id: i64) -> AppResult<String> {
    let advanced: Option<i64> = tx
        .query_row(
            "UPDATE journal_entry_sequences SET last_value = last_value + 1
             WHERE organization_id = ?1 RETURNING last_value",
            params![organization_id],
            |r| r.get(0),
        )
        .optional()?;
    let value = if let Some(value) = advanced {
        value
    } else {
        tx.execute(
            "INSERT INTO journal_entry_sequences (organization_id, last_value) VALUES (?1, 1)",
            params![organization_id],
        )?;
        1
    };
    Ok(format!("JE-{value:06}"))
}

fn insert_draft(
    tx: &Transaction<'_>,
    organization_id: i64,
    entry: &NewEntry,
    reverses_entry_id: Option<i64>,
) -> AppResult<i64> {
    let currency = organization_currency(tx, organization_id)?;
    validate(entry, currency)?;
    check_period(
        tx,
        organization_id,
        entry.fiscal_period_id,
        &entry.entry_date,
    )?;
    let number = next_entry_number(tx, organization_id)?;
    let created_at = db::now(tx)?;
    tx.execute(
        "INSERT INTO journal_entries
            (organization_id, fiscal_period_id, entry_number, entry_date, description, status, origin,
             reverses_entry_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'draft', ?6, ?7, ?8)",
        params![
            organization_id,
            entry.fiscal_period_id,
            number,
            entry.entry_date,
            entry.description.trim(),
            entry.origin.as_str(),
            reverses_entry_id,
            created_at
        ],
    )?;
    let entry_id = tx.last_insert_rowid();
    let mut stmt = tx.prepare_cached(
        "INSERT INTO journal_lines
            (organization_id, journal_entry_id, line_number, account_id, department_id, fund_id,
             project_id, vendor_id, debit_minor, credit_minor, currency_code, memo)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?;
    for (index, line) in entry.lines.iter().enumerate() {
        let amount = line.amount.to_storage_minor()?;
        let (debit, credit) = match line.side {
            Side::Debit => (amount, 0),
            Side::Credit => (0, amount),
        };
        stmt.execute(params![
            organization_id,
            entry_id,
            i64::try_from(index + 1).map_err(|_| MoneyError::Overflow)?,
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

/// Insert a validated draft entry and its lines. Returns the entry id.
pub fn create_draft(
    tx: &Transaction<'_>,
    organization_id: i64,
    entry: &NewEntry,
) -> AppResult<i64> {
    insert_draft(tx, organization_id, entry, None)
}

/// Post a draft entry. The database re-checks balance, period, currency and
/// reversal rules, and records the audit event in the same statement.
pub fn post(
    tx: &Transaction<'_>,
    organization_id: i64,
    entry_id: i64,
    actor: &str,
) -> AppResult<()> {
    if actor.trim().is_empty() {
        return Err(AppError::validation("posting requires an actor"));
    }
    let posted_at = db::now(tx)?;
    let changed = tx.execute(
        "UPDATE journal_entries SET status = 'posted', posted_at = ?1, posted_by = ?2
         WHERE id = ?3 AND organization_id = ?4 AND status = 'draft'",
        params![posted_at, actor, entry_id, organization_id],
    )?;
    if changed == 0 {
        return Err(AppError::NotFound(format!(
            "draft journal entry {entry_id} for this organization"
        )));
    }
    Ok(())
}

/// Create and post in one step, inside the caller's transaction.
pub fn create_and_post(
    tx: &Transaction<'_>,
    organization_id: i64,
    entry: &NewEntry,
    actor: &str,
) -> AppResult<i64> {
    let id = create_draft(tx, organization_id, entry)?;
    post(tx, organization_id, id, actor)?;
    Ok(id)
}

/// Where and when to record a reversing entry.
#[derive(Debug, Clone)]
pub struct Reversal {
    pub fiscal_period_id: i64,
    pub entry_date: String,
    pub description: String,
}

/// Post an entry that exactly mirrors a posted entry (debits and credits
/// swapped on the same accounts and dimensions). An entry can be reversed once.
pub fn reverse(
    tx: &Transaction<'_>,
    organization_id: i64,
    original_id: i64,
    reversal: &Reversal,
    actor: &str,
) -> AppResult<i64> {
    let status: Option<String> = tx
        .query_row(
            "SELECT status FROM journal_entries WHERE id = ?1 AND organization_id = ?2",
            params![original_id, organization_id],
            |r| r.get(0),
        )
        .optional()?;
    match status.as_deref() {
        None => {
            return Err(AppError::NotFound(format!(
                "journal entry {original_id} for this organization"
            )))
        }
        Some("posted") => {}
        Some(_) => return Err(AppError::validation("only posted entries can be reversed")),
    }
    let already: i64 = tx.query_row(
        "SELECT count(*) FROM journal_entries
         WHERE organization_id = ?1 AND reverses_entry_id = ?2 AND status = 'posted'",
        params![organization_id, original_id],
        |r| r.get(0),
    )?;
    if already > 0 {
        return Err(AppError::validation("this entry has already been reversed"));
    }
    let currency = organization_currency(tx, organization_id)?;
    let mut stmt = tx.prepare(
        "SELECT account_id, department_id, fund_id, project_id, vendor_id, debit_minor, credit_minor, memo
         FROM journal_lines WHERE journal_entry_id = ?1 ORDER BY line_number",
    )?;
    let lines = stmt
        .query_map(params![original_id], |r| {
            let debit: i64 = r.get(5)?;
            let credit: i64 = r.get(6)?;
            let (side, amount) = if debit > 0 {
                (Side::Credit, debit)
            } else {
                (Side::Debit, credit)
            };
            Ok(NewLine {
                account_id: r.get(0)?,
                side,
                amount: Money::from_minor(amount, currency),
                department_id: r.get(1)?,
                fund_id: r.get(2)?,
                project_id: r.get(3)?,
                vendor_id: r.get(4)?,
                memo: r.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let entry = NewEntry {
        fiscal_period_id: reversal.fiscal_period_id,
        entry_date: reversal.entry_date.clone(),
        description: reversal.description.clone(),
        origin: Origin::Manual,
        lines,
    };
    let id = insert_draft(tx, organization_id, &entry, Some(original_id))?;
    post(tx, organization_id, id, actor)?;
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
    fn enforces_line_ceiling_and_entry_total() {
        let at_max = entry(vec![
            NewLine::new(1, Side::Debit, usd(MAX_LINE_MINOR)),
            NewLine::new(2, Side::Credit, usd(MAX_LINE_MINOR)),
        ]);
        assert!(validate(&at_max, Currency::USD).is_ok());
        let over = entry(vec![
            NewLine::new(1, Side::Debit, usd(MAX_LINE_MINOR + 1)),
            NewLine::new(2, Side::Credit, usd(MAX_LINE_MINOR + 1)),
        ]);
        assert!(validate(&over, Currency::USD)
            .unwrap_err()
            .to_string()
            .contains("exceeds the maximum"));
        // 10,000 maximum lines per side: every line is legal, but the entry
        // total (10^19) does not fit the 64-bit posting check.
        let mut lines = vec![NewLine::new(1, Side::Debit, usd(MAX_LINE_MINOR)); 10_000];
        lines.extend(vec![
            NewLine::new(2, Side::Credit, usd(MAX_LINE_MINOR));
            10_000
        ]);
        assert!(validate(&entry(lines), Currency::USD)
            .unwrap_err()
            .to_string()
            .contains("too large"));
    }

    #[test]
    fn rejects_bad_dates_and_descriptions() {
        let mut e = entry(vec![
            NewLine::new(1, Side::Debit, usd(1)),
            NewLine::new(2, Side::Credit, usd(1)),
        ]);
        for bad in [
            "07/01/2025",
            "2025-02-29",
            "2025-06-31",
            "1899-12-31",
            "2025-13-01",
        ] {
            e.entry_date = bad.into();
            assert!(
                validate(&e, Currency::USD).is_err(),
                "{bad} should be rejected"
            );
        }
        e.entry_date = "2024-02-29".into();
        assert!(validate(&e, Currency::USD).is_ok(), "leap day is valid");
        e.entry_date = "2025-07-01".into();
        e.description = "   ".into();
        assert!(validate(&e, Currency::USD).is_err());
    }
}
