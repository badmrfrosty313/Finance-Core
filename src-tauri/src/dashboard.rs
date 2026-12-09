//! Dashboard metrics calculated from posted journal lines and the adopted budget.
//!
//! Conventions (shared with VarianceDesk's published methodology):
//! * Revenue is credit-normal (credit - debit); expense is debit-normal.
//! * Favorable variance is positive: revenue above budget, expense below budget.
//! * Variance percent = favorable variance / |budget|, undefined when budget is zero.
//! * "Year to date" means fiscal periods 1..=selected period of the selected fiscal year.
//! * Department and fund tables include an "Unassigned" row for activity with no
//!   department or fund, and every breakdown must reconcile exactly to the
//!   organization totals; a mismatch is an integrity error, never a silent gap.
//!
//! Aggregation is exact and cannot overflow: SQL sums each amount's high part
//! (amount / 10^9) and low part (amount % 10^9) separately, which with the 10^15
//! line ceiling keeps both sums far inside 64 bits, and Rust recombines them
//! into 128-bit totals with checked arithmetic.

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::money::{percent_of, Currency, Money, MoneyError, RoundingPolicy};
use crate::reference::{self, FiscalPeriodDto, OrganizationDto};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Revenue,
    Expense,
}

impl Kind {
    fn from_type(account_type: &str) -> Option<Kind> {
        match account_type {
            "revenue" => Some(Kind::Revenue),
            "expense" => Some(Kind::Expense),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VarianceDto {
    pub actual: Money,
    pub budget: Money,
    pub favorable_variance: Money,
    /// Decimal string with one place, e.g. "-3.4"; null when the budget is zero.
    pub favorable_variance_percent: Option<String>,
    pub favorable: bool,
}

fn variance(kind: Kind, actual: Money, budget: Money) -> AppResult<VarianceDto> {
    let favorable_variance = match kind {
        Kind::Revenue => actual.checked_sub(budget)?,
        Kind::Expense => budget.checked_sub(actual)?,
    };
    let percent = percent_of(
        favorable_variance,
        budget.checked_abs()?,
        1,
        RoundingPolicy::HalfAwayFromZero,
    )?;
    Ok(VarianceDto {
        actual,
        budget,
        favorable_variance,
        favorable_variance_percent: percent.map(|p| p.to_string()),
        favorable: !favorable_variance.is_negative(),
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryDto {
    pub revenue_period: Money,
    pub expenses_period: Money,
    pub change_in_net_assets_period: Money,
    pub revenue_ytd: VarianceDto,
    pub expenses_ytd: VarianceDto,
    pub change_in_net_assets_ytd: VarianceDto,
    pub cash_balance: Money,
    pub operating_margin_ytd_percent: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrialBalanceDto {
    pub total_debits: Money,
    pub total_credits: Money,
    pub difference: Money,
    pub balanced: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DepartmentRowDto {
    /// `None` for the Unassigned row (activity with no department).
    pub code: Option<String>,
    pub name: String,
    pub revenue: VarianceDto,
    pub expenses: VarianceDto,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountRowDto {
    pub code: String,
    pub name: String,
    pub account_type: String,
    pub variance: VarianceDto,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FundRowDto {
    /// `None` for the Unassigned row (activity with no fund).
    pub code: Option<String>,
    pub name: String,
    pub restriction: Option<String>,
    pub revenue: Money,
    pub expenses: Money,
    pub net: Money,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendPointDto {
    pub period_id: i64,
    pub name: String,
    pub period_number: i64,
    pub revenue: Money,
    pub expenses: Money,
    pub budget_revenue: Money,
    pub budget_expenses: Money,
    pub has_actuals: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityDto {
    pub posted_entries_period: i64,
    pub posted_entries_ytd: i64,
    pub journal_lines_ytd: i64,
    pub budget_version: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardDto {
    pub organization: OrganizationDto,
    pub period: FiscalPeriodDto,
    pub ytd_label: String,
    pub summary: SummaryDto,
    pub trial_balance: TrialBalanceDto,
    pub departments: Vec<DepartmentRowDto>,
    pub accounts: Vec<AccountRowDto>,
    pub funds: Vec<FundRowDto>,
    pub trend: Vec<TrendPointDto>,
    pub activity: ActivityDto,
}

#[derive(Clone, Copy)]
enum Dim {
    Total,
    Account,
    Department,
    Fund,
    Period,
}

/// Divisor for the exact split aggregation described in the module docs.
const SPLIT: i64 = 1_000_000_000;

/// SQL that sums `column` as an exact (high, low) pair; see [`combine`].
fn split_sum(column: &str) -> String {
    format!("ifnull(sum({column} / {SPLIT}), 0), ifnull(sum({column} % {SPLIT}), 0)")
}

/// Recombine a split sum into an exact 128-bit total.
fn combine(high: i64, low: i64) -> AppResult<i128> {
    i128::from(high)
        .checked_mul(i128::from(SPLIT))
        .and_then(|h| h.checked_add(i128::from(low)))
        .ok_or(AppError::Money(MoneyError::Overflow))
}

/// Natural-balance amount for an account type.
fn natural(kind: Kind, debit: i128, credit: i128) -> AppResult<i128> {
    match kind {
        Kind::Expense => debit.checked_sub(credit),
        Kind::Revenue => credit.checked_sub(debit),
    }
    .ok_or(AppError::Money(MoneyError::Overflow))
}

type Totals = HashMap<(Option<i64>, Kind), i128>;

fn add(map: &mut Totals, key: (Option<i64>, Kind), value: i128) -> AppResult<()> {
    let slot = map.entry(key).or_insert(0);
    *slot = slot
        .checked_add(value)
        .ok_or(AppError::Money(MoneyError::Overflow))?;
    Ok(())
}

/// Posted revenue/expense activity for fiscal periods `from..=to`, grouped by `dim`.
fn actuals(
    conn: &Connection,
    org: i64,
    fiscal_year: i64,
    from: i64,
    to: i64,
    dim: Dim,
) -> AppResult<Totals> {
    // `key` is chosen from a fixed set; no caller input reaches the SQL text.
    let key = match dim {
        Dim::Total => "NULL",
        Dim::Account => "l.account_id",
        Dim::Department => "l.department_id",
        Dim::Fund => "l.fund_id",
        Dim::Period => "e.fiscal_period_id",
    };
    let (debits, credits) = (split_sum("l.debit_minor"), split_sum("l.credit_minor"));
    let sql = format!(
        "SELECT {key}, a.account_type, {debits}, {credits}
         FROM journal_lines l
         JOIN journal_entries e ON e.id = l.journal_entry_id AND e.organization_id = l.organization_id
         JOIN accounts a        ON a.id = l.account_id       AND a.organization_id = l.organization_id
         JOIN fiscal_periods p  ON p.id = e.fiscal_period_id AND p.organization_id = e.organization_id
         WHERE l.organization_id = ?1 AND e.status = 'posted'
           AND p.fiscal_year = ?2 AND p.period_number BETWEEN ?3 AND ?4
           AND a.account_type IN ('revenue', 'expense')
         GROUP BY 1, 2"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(params![org, fiscal_year, from, to])?;
    let mut totals = Totals::new();
    while let Some(row) = rows.next()? {
        let account_type: String = row.get(1)?;
        if let Some(kind) = Kind::from_type(&account_type) {
            let debit = combine(row.get(2)?, row.get(3)?)?;
            let credit = combine(row.get(4)?, row.get(5)?)?;
            add(
                &mut totals,
                (row.get(0)?, kind),
                natural(kind, debit, credit)?,
            )?;
        }
    }
    Ok(totals)
}

/// Adopted-budget amounts for fiscal periods `from..=to`, grouped by `dim`.
fn budgets(
    conn: &Connection,
    org: i64,
    fiscal_year: i64,
    from: i64,
    to: i64,
    dim: Dim,
) -> AppResult<Totals> {
    let key = match dim {
        Dim::Total => "NULL",
        Dim::Account => "b.account_id",
        Dim::Department => "b.department_id",
        Dim::Fund => "b.fund_id",
        Dim::Period => "b.fiscal_period_id",
    };
    let amounts = split_sum("b.amount_minor");
    let sql = format!(
        "SELECT {key}, a.account_type, {amounts}
         FROM budget_lines b
         JOIN budget_versions v ON v.id = b.budget_version_id AND v.organization_id = b.organization_id
         JOIN accounts a        ON a.id = b.account_id        AND a.organization_id = b.organization_id
         JOIN fiscal_periods p  ON p.id = b.fiscal_period_id  AND p.organization_id = b.organization_id
         WHERE b.organization_id = ?1 AND v.status = 'adopted' AND v.fiscal_year = ?2
           AND p.fiscal_year = ?2 AND p.period_number BETWEEN ?3 AND ?4
           AND a.account_type IN ('revenue', 'expense')
         GROUP BY 1, 2"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(params![org, fiscal_year, from, to])?;
    let mut totals = Totals::new();
    while let Some(row) = rows.next()? {
        let account_type: String = row.get(1)?;
        if let Some(kind) = Kind::from_type(&account_type) {
            add(
                &mut totals,
                (row.get(0)?, kind),
                combine(row.get(2)?, row.get(3)?)?,
            )?;
        }
    }
    Ok(totals)
}

/// Refuse to report if any stored amount is in a currency other than the base currency.
fn ensure_single_currency(conn: &Connection, org: i64) -> AppResult<()> {
    let foreign: i64 = conn.query_row(
        "SELECT (SELECT count(*) FROM journal_lines l WHERE l.organization_id = ?1 AND l.currency_code <> o.base_currency)
              + (SELECT count(*) FROM budget_lines b WHERE b.organization_id = ?1 AND b.currency_code <> o.base_currency)
         FROM organizations o WHERE o.id = ?1",
        params![org],
        |r| r.get(0),
    )?;
    if foreign > 0 {
        return Err(AppError::validation(
            "this organization has amounts in more than one currency; multi-currency reporting is not supported yet",
        ));
    }
    Ok(())
}

/// Breakdown rows must add up exactly to the organization total.
fn reconcile(what: &str, parts: impl Iterator<Item = Money>, total: Money) -> AppResult<()> {
    let sum = Money::sum(total.currency(), parts)?;
    if sum == total {
        Ok(())
    } else {
        Err(AppError::Integrity(format!(
            "{what} rows total {sum} but the organization total is {total}"
        )))
    }
}

#[allow(clippy::too_many_lines)]
pub fn build(conn: &Connection, organization_id: i64, period_id: i64) -> AppResult<DashboardDto> {
    let organization = reference::get_organization(conn, organization_id)?;
    let period = reference::get_fiscal_period(conn, organization_id, period_id)?;
    ensure_single_currency(conn, organization_id)?;
    let currency = Currency::from_code(&organization.base_currency)?;
    let money = |minor: i128| Money::from_minor_i128(minor, currency);
    let fy = period.fiscal_year;
    let pn = period.period_number;
    let org = organization_id;

    let get =
        |t: &Totals, key: Option<i64>, kind: Kind| money(t.get(&(key, kind)).copied().unwrap_or(0));

    // Summary.
    let period_actual = actuals(conn, org, fy, pn, pn, Dim::Total)?;
    let ytd_actual = actuals(conn, org, fy, 1, pn, Dim::Total)?;
    let ytd_budget = budgets(conn, org, fy, 1, pn, Dim::Total)?;
    let revenue_period = get(&period_actual, None, Kind::Revenue);
    let expenses_period = get(&period_actual, None, Kind::Expense);
    let revenue_ytd = get(&ytd_actual, None, Kind::Revenue);
    let expenses_ytd = get(&ytd_actual, None, Kind::Expense);
    let budget_revenue_ytd = get(&ytd_budget, None, Kind::Revenue);
    let budget_expenses_ytd = get(&ytd_budget, None, Kind::Expense);
    let net_ytd = revenue_ytd.checked_sub(expenses_ytd)?;
    let budget_net_ytd = budget_revenue_ytd.checked_sub(budget_expenses_ytd)?;

    // Sums are returned separately: SQLite's `-` operator silently turns integer
    // overflow into a float, so differences are taken in checked Rust arithmetic.
    let debit_credit_sql = format!(
        "{}, {}",
        split_sum("l.debit_minor"),
        split_sum("l.credit_minor")
    );
    let split_pair = |r: &rusqlite::Row<'_>| -> rusqlite::Result<[i64; 4]> {
        Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?])
    };
    let cash = conn.query_row(
        &format!(
            "SELECT {debit_credit_sql}
             FROM journal_lines l
             JOIN journal_entries e ON e.id = l.journal_entry_id AND e.organization_id = l.organization_id
             JOIN accounts a        ON a.id = l.account_id       AND a.organization_id = l.organization_id
             WHERE l.organization_id = ?1 AND e.status = 'posted' AND a.is_cash = 1 AND e.entry_date <= ?2"
        ),
        params![org, period.end_date],
        split_pair,
    )?;
    let cash_minor = natural(
        Kind::Expense,
        combine(cash[0], cash[1])?,
        combine(cash[2], cash[3])?,
    )?;

    let summary = SummaryDto {
        revenue_period,
        expenses_period,
        change_in_net_assets_period: revenue_period.checked_sub(expenses_period)?,
        revenue_ytd: variance(Kind::Revenue, revenue_ytd, budget_revenue_ytd)?,
        expenses_ytd: variance(Kind::Expense, expenses_ytd, budget_expenses_ytd)?,
        // Net result behaves like revenue: above budget is favorable.
        change_in_net_assets_ytd: variance(Kind::Revenue, net_ytd, budget_net_ytd)?,
        cash_balance: money(cash_minor),
        operating_margin_ytd_percent: percent_of(
            net_ytd,
            revenue_ytd,
            1,
            RoundingPolicy::HalfAwayFromZero,
        )?
        .map(|p| p.to_string()),
    };

    // Trial balance of everything posted through the period end.
    let tb = conn.query_row(
        &format!(
            "SELECT {debit_credit_sql}
             FROM journal_lines l
             JOIN journal_entries e ON e.id = l.journal_entry_id AND e.organization_id = l.organization_id
             WHERE l.organization_id = ?1 AND e.status = 'posted' AND e.entry_date <= ?2"
        ),
        params![org, period.end_date],
        split_pair,
    )?;
    let total_debits = money(combine(tb[0], tb[1])?);
    let total_credits = money(combine(tb[2], tb[3])?);
    let difference = total_debits.checked_sub(total_credits)?;
    let trial_balance = TrialBalanceDto {
        total_debits,
        total_credits,
        difference,
        balanced: difference.is_zero(),
    };

    // Departments.
    let dept_actual = actuals(conn, org, fy, 1, pn, Dim::Department)?;
    let dept_budget = budgets(conn, org, fy, 1, pn, Dim::Department)?;
    let mut departments = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, code, name FROM departments WHERE organization_id = ?1 ORDER BY code",
        )?;
        let rows = stmt.query_map(params![org], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (id, code, name) = row?;
            departments.push(DepartmentRowDto {
                code: Some(code),
                name,
                revenue: variance(
                    Kind::Revenue,
                    get(&dept_actual, Some(id), Kind::Revenue),
                    get(&dept_budget, Some(id), Kind::Revenue),
                )?,
                expenses: variance(
                    Kind::Expense,
                    get(&dept_actual, Some(id), Kind::Expense),
                    get(&dept_budget, Some(id), Kind::Expense),
                )?,
            });
        }
    }

    let unassigned_department = DepartmentRowDto {
        code: None,
        name: "Unassigned".into(),
        revenue: variance(
            Kind::Revenue,
            get(&dept_actual, None, Kind::Revenue),
            get(&dept_budget, None, Kind::Revenue),
        )?,
        expenses: variance(
            Kind::Expense,
            get(&dept_actual, None, Kind::Expense),
            get(&dept_budget, None, Kind::Expense),
        )?,
    };
    if [
        &unassigned_department.revenue,
        &unassigned_department.expenses,
    ]
    .iter()
    .any(|v| !v.actual.is_zero() || !v.budget.is_zero())
    {
        departments.push(unassigned_department);
    }
    reconcile(
        "department revenue",
        departments.iter().map(|d| d.revenue.actual),
        summary.revenue_ytd.actual,
    )?;
    reconcile(
        "department expense",
        departments.iter().map(|d| d.expenses.actual),
        summary.expenses_ytd.actual,
    )?;
    reconcile(
        "department revenue budget",
        departments.iter().map(|d| d.revenue.budget),
        summary.revenue_ytd.budget,
    )?;
    reconcile(
        "department expense budget",
        departments.iter().map(|d| d.expenses.budget),
        summary.expenses_ytd.budget,
    )?;

    // Revenue and expense accounts.
    let acct_actual = actuals(conn, org, fy, 1, pn, Dim::Account)?;
    let acct_budget = budgets(conn, org, fy, 1, pn, Dim::Account)?;
    let mut accounts = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, code, name, account_type FROM accounts
             WHERE organization_id = ?1 AND account_type IN ('revenue', 'expense') ORDER BY code",
        )?;
        let rows = stmt.query_map(params![org], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        for row in rows {
            let (id, code, name, account_type) = row?;
            let Some(kind) = Kind::from_type(&account_type) else {
                continue;
            };
            accounts.push(AccountRowDto {
                code,
                name,
                account_type,
                variance: variance(
                    kind,
                    get(&acct_actual, Some(id), kind),
                    get(&acct_budget, Some(id), kind),
                )?,
            });
        }
    }

    for kind in [Kind::Revenue, Kind::Expense] {
        let (label, total) = match kind {
            Kind::Revenue => ("account revenue", summary.revenue_ytd.actual),
            Kind::Expense => ("account expense", summary.expenses_ytd.actual),
        };
        reconcile(
            label,
            accounts
                .iter()
                .filter(|a| Kind::from_type(&a.account_type) == Some(kind))
                .map(|a| a.variance.actual),
            total,
        )?;
    }

    // Funds.
    let fund_actual = actuals(conn, org, fy, 1, pn, Dim::Fund)?;
    let mut funds = Vec::new();
    {
        let mut stmt = conn
            .prepare("SELECT id, code, name, restriction FROM funds WHERE organization_id = ?1 ORDER BY code")?;
        let rows = stmt.query_map(params![org], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        for row in rows {
            let (id, code, name, restriction) = row?;
            let revenue = get(&fund_actual, Some(id), Kind::Revenue);
            let expenses = get(&fund_actual, Some(id), Kind::Expense);
            funds.push(FundRowDto {
                code: Some(code),
                name,
                restriction: Some(restriction),
                revenue,
                expenses,
                net: revenue.checked_sub(expenses)?,
            });
        }
    }

    let unassigned_revenue = get(&fund_actual, None, Kind::Revenue);
    let unassigned_expenses = get(&fund_actual, None, Kind::Expense);
    if !unassigned_revenue.is_zero() || !unassigned_expenses.is_zero() {
        funds.push(FundRowDto {
            code: None,
            name: "Unassigned".into(),
            restriction: None,
            revenue: unassigned_revenue,
            expenses: unassigned_expenses,
            net: unassigned_revenue.checked_sub(unassigned_expenses)?,
        });
    }
    reconcile(
        "fund revenue",
        funds.iter().map(|f| f.revenue),
        summary.revenue_ytd.actual,
    )?;
    reconcile(
        "fund expense",
        funds.iter().map(|f| f.expenses),
        summary.expenses_ytd.actual,
    )?;

    // Monthly trend across the whole fiscal year.
    let periods = reference::list_fiscal_periods(conn, org)?;
    let trend_actual = actuals(conn, org, fy, 1, 13, Dim::Period)?;
    let trend_budget = budgets(conn, org, fy, 1, 13, Dim::Period)?;
    let trend: Vec<TrendPointDto> = periods
        .iter()
        .filter(|p| p.fiscal_year == fy)
        .map(|p| TrendPointDto {
            period_id: p.id,
            name: p.name.clone(),
            period_number: p.period_number,
            revenue: get(&trend_actual, Some(p.id), Kind::Revenue),
            expenses: get(&trend_actual, Some(p.id), Kind::Expense),
            budget_revenue: get(&trend_budget, Some(p.id), Kind::Revenue),
            budget_expenses: get(&trend_budget, Some(p.id), Kind::Expense),
            has_actuals: p.posted_entry_count > 0,
        })
        .collect();

    let (posted_entries_ytd, journal_lines_ytd): (i64, i64) = conn.query_row(
        "SELECT count(DISTINCT e.id), count(l.id)
         FROM journal_entries e
         JOIN fiscal_periods p ON p.id = e.fiscal_period_id
         LEFT JOIN journal_lines l ON l.journal_entry_id = e.id
         WHERE e.organization_id = ?1 AND e.status = 'posted' AND p.fiscal_year = ?2 AND p.period_number <= ?3",
        params![org, fy, pn],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let budget_version: Option<String> = conn
        .query_row(
            "SELECT name FROM budget_versions WHERE organization_id = ?1 AND fiscal_year = ?2 AND status = 'adopted'",
            params![org, fy],
            |r| r.get(0),
        )
        .optional()?;

    reconcile(
        "monthly trend revenue",
        trend
            .iter()
            .filter(|t: &&TrendPointDto| t.period_number <= pn)
            .map(|t| t.revenue),
        summary.revenue_ytd.actual,
    )?;

    Ok(DashboardDto {
        ytd_label: format!("FY{fy} through {}", period.name),
        activity: ActivityDto {
            posted_entries_period: period.posted_entry_count,
            posted_entries_ytd,
            journal_lines_ytd,
            budget_version,
        },
        organization,
        period,
        summary,
        trial_balance,
        departments,
        accounts,
        funds,
        trend,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(minor: i64) -> Money {
        Money::from_minor(minor, Currency::USD)
    }

    #[test]
    fn favorable_variance_direction() {
        let rev = variance(Kind::Revenue, usd(11_000), usd(10_000)).unwrap();
        assert_eq!(rev.favorable_variance, usd(1_000));
        assert!(rev.favorable);
        assert_eq!(rev.favorable_variance_percent.as_deref(), Some("10.0"));

        let exp = variance(Kind::Expense, usd(11_000), usd(10_000)).unwrap();
        assert_eq!(exp.favorable_variance, usd(-1_000));
        assert!(!exp.favorable);
        assert_eq!(exp.favorable_variance_percent.as_deref(), Some("-10.0"));

        let no_budget = variance(Kind::Expense, usd(500), usd(0)).unwrap();
        assert_eq!(no_budget.favorable_variance_percent, None);
    }
}
