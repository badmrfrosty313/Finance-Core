//! Synthetic demonstration data.
//!
//! Every organization, person-free vendor name, fund, and amount here is
//! invented. Organizations are flagged `is_synthetic = 1` and their names say
//! "(Synthetic Demo)". Entries are generated deterministically (no randomness),
//! posted through the same validated ledger path as real data, and tagged with
//! origin `synthetic`.

use std::collections::HashMap;

use rusqlite::{params, Connection};
use rust_decimal::Decimal;
use serde::Serialize;

use crate::audit::{self, NewEvent};
use crate::db;
use crate::error::{AppError, AppResult};
use crate::ledger::{self, NewEntry, NewLine, Origin, Side};
use crate::money::{decimal, Currency, Money, RoundingPolicy};
use crate::reference;

pub struct DemoProfile {
    pub code: &'static str,
    pub name: &'static str,
    pub fiscal_year_start_month: u32,
    /// Fiscal years are named for the calendar year in which they end.
    pub fiscal_year: i32,
    /// Multiplier applied to every base amount, as a decimal string.
    pub scale: &'static str,
}

pub const PROFILES: &[DemoProfile] = &[
    DemoProfile {
        code: "HCS-DEMO",
        name: "Harborlight Community Services (Synthetic Demo)",
        fiscal_year_start_month: 7,
        fiscal_year: 2026,
        scale: "1",
    },
    DemoProfile {
        code: "LFRC-DEMO",
        name: "Lakeview Family Resource Center (Synthetic Demo)",
        fiscal_year_start_month: 1,
        fiscal_year: 2026,
        scale: "0.45",
    },
];

/// Seasonal giving pattern by fiscal month, in percent of the base amount.
const SEASON: [i64; 12] = [92, 95, 100, 104, 110, 125, 88, 90, 98, 102, 106, 115];

const ACCOUNTS: &[(&str, &str, &str, bool)] = &[
    ("1000", "Operating Cash", "asset", true),
    ("1100", "Grants Receivable", "asset", false),
    ("1200", "Prepaid Expenses", "asset", false),
    ("1500", "Furniture & Equipment", "asset", false),
    ("2000", "Accounts Payable", "liability", false),
    (
        "3000",
        "Net Assets Without Donor Restrictions",
        "equity",
        false,
    ),
    (
        "3100",
        "Net Assets With Donor Restrictions",
        "equity",
        false,
    ),
    ("4000", "Individual Contributions", "revenue", false),
    ("4100", "Foundation Grants", "revenue", false),
    ("4200", "Government Grants", "revenue", false),
    ("4300", "Program Service Fees", "revenue", false),
    ("4400", "Special Events", "revenue", false),
    ("5000", "Salaries & Wages", "expense", false),
    ("5100", "Benefits & Payroll Taxes", "expense", false),
    ("5200", "Occupancy", "expense", false),
    ("5300", "Program Supplies", "expense", false),
    ("5400", "Professional Services", "expense", false),
    ("5500", "Technology", "expense", false),
    ("5600", "Travel & Mileage", "expense", false),
    ("5700", "Insurance", "expense", false),
];

const DEPARTMENTS: &[(&str, &str)] = &[
    ("ADM", "Administration & Finance"),
    ("FDV", "Fundraising & Development"),
    ("YTH", "Youth Programs"),
    ("FOOD", "Food Security"),
    ("HSG", "Housing Assistance"),
];

const FUNDS: &[(&str, &str, &str)] = &[
    (
        "GEN",
        "General Operating Fund",
        "without_donor_restrictions",
    ),
    (
        "BRK",
        "Brightwater Youth Learning Grant",
        "with_donor_restrictions",
    ),
    (
        "CNTY",
        "County Housing Stability Grant",
        "with_donor_restrictions",
    ),
];

const PROJECTS: &[(&str, &str, &str)] = &[
    ("SUMMER", "Summer Learning Program", "BRK"),
    ("RRH", "Rapid Rehousing", "CNTY"),
    ("PANTRY", "Mobile Pantry", "GEN"),
];

const VENDORS: &[(&str, &str)] = &[
    ("V-RENT", "Bayside Property Management (Synthetic)"),
    ("V-FOOD", "Greenfield Food Wholesale (Synthetic)"),
    (
        "V-SUPPLY",
        "Northgate Office & Classroom Supply (Synthetic)",
    ),
    ("V-CPA", "Riverstone CPA Partners (Synthetic)"),
    ("V-IT", "Clearpath IT Services (Synthetic)"),
    ("V-INS", "Harbor Mutual Insurance (Synthetic)"),
];

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DemoLoadReport {
    pub created: Vec<String>,
    pub already_present: Vec<String>,
}

/// Load every demo organization that is not already present. Idempotent.
pub fn load(conn: &mut Connection, actor: &str) -> AppResult<DemoLoadReport> {
    let mut report = DemoLoadReport::default();
    for profile in PROFILES {
        if reference::organization_id_by_code(conn, profile.code)?.is_some() {
            report.already_present.push(profile.name.to_owned());
            continue;
        }
        let tx = conn.transaction()?;
        seed_organization(&tx, profile, actor)?;
        tx.commit()?;
        report.created.push(profile.name.to_owned());
    }
    Ok(report)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 31,
    }
}

const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Calendar (year, month) for fiscal month 1..=12.
fn calendar_month(profile: &DemoProfile, fiscal_month: u32) -> (i32, u32) {
    let start = profile.fiscal_year_start_month;
    let first_year = if start == 1 {
        profile.fiscal_year
    } else {
        profile.fiscal_year - 1
    };
    let offset = (start - 1) + (fiscal_month - 1);
    let year_offset = i32::try_from(offset / 12).unwrap_or(0);
    (first_year + year_offset, offset % 12 + 1)
}

struct Period {
    id: i64,
    year: i32,
    month: u32,
}

impl Period {
    fn date(&self, day: u32) -> String {
        let day = day.min(days_in_month(self.year, self.month));
        format!("{:04}-{:02}-{:02}", self.year, self.month, day)
    }

    fn end(&self) -> String {
        self.date(31)
    }
}

struct Ids(HashMap<&'static str, i64>);

/// A synthetic vendor invoice posted on account.
struct Invoice {
    description: &'static str,
    account: &'static str,
    department: &'static str,
    fund: i64,
    project: Option<&'static str>,
    vendor: &'static str,
    amount: Money,
}

impl Ids {
    fn get(&self, code: &str) -> AppResult<i64> {
        self.0
            .get(code)
            .copied()
            .ok_or_else(|| AppError::NotFound(format!("demo reference '{code}'")))
    }
}

fn insert_all<T>(
    conn: &Connection,
    sql: &str,
    rows: &'static [T],
    code: fn(&T) -> &'static str,
    bind: impl Fn(&mut rusqlite::CachedStatement<'_>, &T) -> rusqlite::Result<usize>,
) -> AppResult<Ids> {
    let mut ids = HashMap::new();
    let mut stmt = conn.prepare_cached(sql)?;
    for row in rows {
        bind(&mut stmt, row)?;
        ids.insert(code(row), conn.last_insert_rowid());
    }
    Ok(Ids(ids))
}

#[allow(clippy::too_many_lines)]
fn seed_organization(conn: &Connection, profile: &DemoProfile, actor: &str) -> AppResult<i64> {
    let usd = Currency::USD;
    let now = db::now(conn)?;
    conn.execute(
        "INSERT INTO organizations (code, name, base_currency, fiscal_year_start_month, is_synthetic, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 1, ?5, ?5)",
        params![profile.code, profile.name, usd.code(), profile.fiscal_year_start_month, now],
    )?;
    let org = conn.last_insert_rowid();

    // Fiscal periods.
    let mut periods = Vec::with_capacity(12);
    for fiscal_month in 1..=12_u32 {
        let (year, month) = calendar_month(profile, fiscal_month);
        let month_name = MONTH_NAMES
            .get(usize::try_from(month - 1).unwrap_or(0))
            .copied()
            .unwrap_or("?");
        conn.execute(
            "INSERT INTO fiscal_periods (organization_id, fiscal_year, period_number, name, start_date, end_date, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'open')",
            params![
                org,
                profile.fiscal_year,
                fiscal_month,
                format!("{month_name} {year}"),
                format!("{year:04}-{month:02}-01"),
                format!("{year:04}-{month:02}-{:02}", days_in_month(year, month)),
            ],
        )?;
        periods.push(Period {
            id: conn.last_insert_rowid(),
            year,
            month,
        });
    }

    let accounts = insert_all(
        conn,
        "INSERT INTO accounts (organization_id, code, name, account_type, normal_balance, is_cash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        ACCOUNTS,
        |a| a.0,
        |s, (code, name, kind, cash)| {
            let normal = if matches!(*kind, "asset" | "expense") {
                "debit"
            } else {
                "credit"
            };
            s.execute(params![org, code, name, kind, normal, cash])
        },
    )?;
    let depts = insert_all(
        conn,
        "INSERT INTO departments (organization_id, code, name) VALUES (?1, ?2, ?3)",
        DEPARTMENTS,
        |d| d.0,
        |s, (code, name)| s.execute(params![org, code, name]),
    )?;
    let funds = insert_all(
        conn,
        "INSERT INTO funds (organization_id, code, name, restriction) VALUES (?1, ?2, ?3, ?4)",
        FUNDS,
        |f| f.0,
        |s, (code, name, restriction)| s.execute(params![org, code, name, restriction]),
    )?;
    let projects = {
        let mut ids = HashMap::new();
        for (code, name, fund) in PROJECTS {
            conn.execute(
                "INSERT INTO projects (organization_id, code, name, fund_id) VALUES (?1, ?2, ?3, ?4)",
                params![org, code, name, funds.get(fund)?],
            )?;
            ids.insert(*code, conn.last_insert_rowid());
        }
        Ids(ids)
    };
    let vendors = insert_all(
        conn,
        "INSERT INTO vendors (organization_id, code, name) VALUES (?1, ?2, ?3)",
        VENDORS,
        |v| v.0,
        |s, (code, name)| s.execute(params![org, code, name]),
    )?;

    let scale = decimal(profile.scale)?;
    // Base dollars x percent x profile scale, rounded half away from zero to cents.
    let amt = |dollars: i64, percent: i64| -> AppResult<Money> {
        let factor = scale * Decimal::from(percent) / Decimal::ONE_HUNDRED;
        Ok(Money::from_minor(dollars * 100, usd)
            .mul_decimal(factor, RoundingPolicy::HalfAwayFromZero)?)
    };
    let a = |code: &str| accounts.get(code);
    let dr =
        |code: &str, m: Money| -> AppResult<NewLine> { Ok(NewLine::new(a(code)?, Side::Debit, m)) };
    let cr = |code: &str, m: Money| -> AppResult<NewLine> {
        Ok(NewLine::new(a(code)?, Side::Credit, m))
    };
    let gen = funds.get("GEN")?;

    let post =
        |period: &Period, date: String, description: &str, lines: Vec<NewLine>| -> AppResult<i64> {
            ledger::create_and_post(
                conn,
                org,
                &NewEntry {
                    fiscal_period_id: period.id,
                    entry_date: date,
                    description: description.to_owned(),
                    origin: Origin::Synthetic,
                    lines,
                },
                actor,
            )
        };

    let first = periods
        .first()
        .ok_or_else(|| AppError::validation("no fiscal periods generated"))?;

    // Opening balances.
    let opening_ap = amt(22_000, 100)?;
    post(
        first,
        first.date(1),
        "Opening balances (synthetic)",
        vec![
            dr("1000", amt(450_000, 100)?)?.fund(gen),
            dr("1200", amt(15_000, 100)?)?.fund(gen),
            dr("1500", amt(120_000, 100)?)?.fund(gen),
            cr("2000", opening_ap)?.fund(gen),
            cr("3000", amt(433_000, 100)?)?.fund(gen),
            cr("3100", amt(130_000, 100)?)?.fund(funds.get("BRK")?),
        ],
    )?;

    let mut ap_due: Vec<(Option<i64>, Money)> = vec![(None, opening_ap)];
    let mut prior_county_grant: Option<Money> = None;

    for (index, period) in periods.iter().enumerate() {
        let m = i64::try_from(index + 1).unwrap_or(1);
        let season = SEASON.get(index).copied().unwrap_or(100);

        // Pay last month's payables.
        if !ap_due.is_empty() {
            let total = Money::sum(usd, ap_due.iter().map(|(_, amount)| *amount))?;
            let mut lines = Vec::with_capacity(ap_due.len() + 1);
            for (vendor, amount) in ap_due.drain(..) {
                let line = dr("2000", amount)?.fund(gen);
                lines.push(match vendor {
                    Some(v) => line.vendor(v),
                    None => line,
                });
            }
            lines.push(cr("1000", total)?.fund(gen));
            post(period, period.date(8), "Vendor payments", lines)?;
        }

        // Contributions and fees.
        let contributions = amt(38_500, season)?;
        post(
            period,
            period.date(15),
            "Individual contributions received",
            vec![
                dr("1000", contributions)?.fund(gen),
                cr("4000", contributions)?
                    .department(depts.get("FDV")?)
                    .fund(gen),
            ],
        )?;
        let fees = amt(4_200, season)?;
        post(
            period,
            period.date(18),
            "Program service fees",
            vec![
                dr("1000", fees)?.fund(gen),
                cr("4300", fees)?
                    .department(depts.get("FOOD")?)
                    .fund(gen)
                    .project(projects.get("PANTRY")?),
            ],
        )?;
        if m == 4 || m == 10 {
            let event = amt(24_000, 100)?;
            post(
                period,
                period.date(20),
                "Community benefit event proceeds",
                vec![
                    dr("1000", event)?.fund(gen),
                    cr("4400", event)?.department(depts.get("FDV")?).fund(gen),
                ],
            )?;
        }

        // Restricted grants: recognize monthly, collect on schedule.
        let brk = funds.get("BRK")?;
        let foundation = amt(12_500, 100)?;
        post(
            period,
            period.end(),
            "Brightwater grant revenue recognized",
            vec![
                dr("1100", foundation)?.fund(brk),
                cr("4100", foundation)?
                    .department(depts.get("YTH")?)
                    .fund(brk)
                    .project(projects.get("SUMMER")?),
            ],
        )?;
        if m % 3 == 0 {
            let collected = amt(37_500, 100)?;
            post(
                period,
                period.date(25),
                "Brightwater grant quarterly payment",
                vec![
                    dr("1000", collected)?.fund(brk),
                    cr("1100", collected)?.fund(brk),
                ],
            )?;
        }
        let cnty = funds.get("CNTY")?;
        if let Some(previous) = prior_county_grant {
            post(
                period,
                period.date(10),
                "County grant reimbursement received",
                vec![
                    dr("1000", previous)?.fund(cnty),
                    cr("1100", previous)?.fund(cnty),
                ],
            )?;
        }
        let county = amt(21_000 + 250 * m, 100)?;
        post(
            period,
            period.end(),
            "County grant reimbursable expenses billed",
            vec![
                dr("1100", county)?.fund(cnty),
                cr("4200", county)?
                    .department(depts.get("HSG")?)
                    .fund(cnty)
                    .project(projects.get("RRH")?),
            ],
        )?;
        prior_county_grant = Some(county);

        // Payroll: salaries and 24% benefits by department; Youth split 50/50
        // between the general fund and the Brightwater grant.
        let benefit_rate = decimal("0.24")?;
        let mut payroll = Vec::new();
        for (dept, base) in [
            ("ADM", 9_500),
            ("FDV", 6_000),
            ("YTH", 12_500),
            ("FOOD", 8_000),
            ("HSG", 10_000),
        ] {
            let salary = amt(base, 100)?;
            let dept_id = depts.get(dept)?;
            let splits: Vec<(i64, Option<i64>, Money)> = match dept {
                "YTH" => {
                    let parts = salary.allocate(&[1, 1])?;
                    vec![
                        (gen, None, parts[0]),
                        (brk, Some(projects.get("SUMMER")?), parts[1]),
                    ]
                }
                "HSG" => vec![(cnty, Some(projects.get("RRH")?), salary)],
                _ => vec![(gen, None, salary)],
            };
            for (fund, project, amount) in splits {
                for (account, value) in [
                    ("5000", amount),
                    (
                        "5100",
                        amount.mul_decimal(benefit_rate, RoundingPolicy::HalfAwayFromZero)?,
                    ),
                ] {
                    let line = dr(account, value)?.department(dept_id).fund(fund);
                    payroll.push(match project {
                        Some(p) => line.project(p),
                        None => line,
                    });
                }
            }
        }
        let payroll_total = Money::sum(usd, payroll.iter().map(|l| l.amount))?;
        payroll.push(cr("1000", payroll_total)?.fund(gen));
        post(period, period.end(), "Payroll and benefits", payroll)?;

        // Vendor invoices on account, paid the following month.
        let invoice = |description: &'static str,
                       account: &'static str,
                       department: &'static str,
                       fund: i64,
                       project: Option<&'static str>,
                       vendor: &'static str,
                       amount: Money| Invoice {
            description,
            account,
            department,
            fund,
            project,
            vendor,
            amount,
        };
        let mut invoices = vec![
            invoice(
                "Office lease",
                "5200",
                "ADM",
                gen,
                None,
                "V-RENT",
                amt(7_200, 100)?,
            ),
            invoice(
                "Pantry food purchases",
                "5300",
                "FOOD",
                gen,
                Some("PANTRY"),
                "V-FOOD",
                amt(5_500, season)?,
            ),
            invoice(
                "Classroom supplies",
                "5300",
                "YTH",
                brk,
                Some("SUMMER"),
                "V-SUPPLY",
                amt(1_900, 100)?,
            ),
            invoice(
                "Bookkeeping services",
                "5400",
                "ADM",
                gen,
                None,
                "V-CPA",
                amt(2_400, 100)?,
            ),
            invoice(
                "Managed IT services",
                "5500",
                "ADM",
                gen,
                None,
                "V-IT",
                amt(1_850, 100)?,
            ),
            invoice(
                "Liability insurance",
                "5700",
                "ADM",
                gen,
                None,
                "V-INS",
                amt(1_250, 100)?,
            ),
        ];
        if m == 6 {
            invoices.push(invoice(
                "Annual audit fieldwork",
                "5400",
                "ADM",
                gen,
                None,
                "V-CPA",
                amt(9_500, 100)?,
            ));
        }
        for inv in invoices {
            let vendor_id = vendors.get(inv.vendor)?;
            let mut expense = dr(inv.account, inv.amount)?
                .department(depts.get(inv.department)?)
                .fund(inv.fund)
                .vendor(vendor_id);
            if let Some(p) = inv.project {
                expense = expense.project(projects.get(p)?);
            }
            post(
                period,
                period.date(5),
                inv.description,
                vec![expense, cr("2000", inv.amount)?.fund(gen).vendor(vendor_id)],
            )?;
            ap_due.push((Some(vendor_id), inv.amount));
        }

        // Staff travel reimbursed directly.
        let travel_hsg = amt(850, 100)?;
        let travel_food = amt(600, 100)?;
        post(
            period,
            period.date(22),
            "Staff mileage reimbursement",
            vec![
                dr("5600", travel_hsg)?
                    .department(depts.get("HSG")?)
                    .fund(cnty),
                dr("5600", travel_food)?
                    .department(depts.get("FOOD")?)
                    .fund(gen),
                cr("1000", travel_hsg.checked_add(travel_food)?)?.fund(gen),
            ],
        )?;
    }

    // Adopted budget: flat monthly amounts (no seasonality), so variances are visible.
    let created_at = db::now(conn)?;
    conn.execute(
        "INSERT INTO budget_versions (organization_id, fiscal_year, name, status, created_at)
         VALUES (?1, ?2, ?3, 'adopted', ?4)",
        params![
            org,
            profile.fiscal_year,
            format!("FY{} Adopted Budget", profile.fiscal_year),
            created_at
        ],
    )?;
    let budget_id = conn.last_insert_rowid();
    let mut budget_stmt = conn.prepare_cached(
        "INSERT INTO budget_lines (organization_id, budget_version_id, fiscal_period_id, account_id, department_id, amount_minor, currency_code)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for (index, period) in periods.iter().enumerate() {
        let m = index + 1;
        let mut cells: Vec<(&str, &str, i64)> = vec![
            ("4000", "FDV", 40_000),
            ("4100", "YTH", 12_500),
            ("4200", "HSG", 22_000),
            ("4300", "FOOD", 4_000),
            ("5000", "ADM", 9_500),
            ("5000", "FDV", 6_000),
            ("5000", "YTH", 12_000),
            ("5000", "FOOD", 8_000),
            ("5000", "HSG", 10_500),
            ("5200", "ADM", 7_200),
            ("5300", "FOOD", 5_200),
            ("5300", "YTH", 2_200),
            ("5400", "ADM", 2_400),
            ("5500", "ADM", 2_000),
            ("5600", "HSG", 1_000),
            ("5600", "FOOD", 500),
            ("5700", "ADM", 1_250),
        ];
        if m == 4 || m == 10 {
            cells.push(("4400", "FDV", 20_000));
        }
        let mut amounts: Vec<(&str, &str, Money)> = Vec::with_capacity(cells.len() + 5);
        for (account, dept, dollars) in cells {
            let amount = amt(dollars, 100)?;
            amounts.push((account, dept, amount));
            if account == "5000" {
                // Budgeted benefits at 25% of salaries.
                amounts.push((
                    "5100",
                    dept,
                    amount.mul_decimal(decimal("0.25")?, RoundingPolicy::HalfAwayFromZero)?,
                ));
            }
        }
        if m == 6 {
            if let Some(cell) = amounts
                .iter_mut()
                .find(|(acct, dept, _)| *acct == "5400" && *dept == "ADM")
            {
                cell.2 = cell.2.checked_add(amt(8_000, 100)?)?;
            }
        }
        for (account, dept, amount) in amounts {
            budget_stmt.execute(params![
                org,
                budget_id,
                period.id,
                a(account)?,
                depts.get(dept)?,
                amount.minor(),
                usd.code()
            ])?;
        }
    }

    audit::record(
        conn,
        NewEvent {
            organization_id: Some(org),
            actor,
            action: "demo.organization_loaded",
            entity_type: Some("organization"),
            entity_id: Some(org),
            detail: serde_json::json!({ "code": profile.code, "synthetic": true }),
        },
    )?;
    Ok(org)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fiscal_calendar_months() {
        let july = &PROFILES[0];
        assert_eq!(calendar_month(july, 1), (2025, 7));
        assert_eq!(calendar_month(july, 6), (2025, 12));
        assert_eq!(calendar_month(july, 7), (2026, 1));
        assert_eq!(calendar_month(july, 12), (2026, 6));
        let january = &PROFILES[1];
        assert_eq!(calendar_month(january, 1), (2026, 1));
        assert_eq!(calendar_month(january, 12), (2026, 12));
    }

    #[test]
    fn leap_years() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(1900, 2), 28);
    }
}
