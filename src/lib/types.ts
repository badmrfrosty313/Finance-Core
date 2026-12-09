// Types mirroring the Rust DTOs in src-tauri/src. Monetary amounts are decimal
// strings with the currency's exact scale; they are never converted to numbers.

export interface MoneyDto {
  amount: string;
  currency: string;
}

export interface OrganizationDto {
  id: number;
  code: string;
  name: string;
  baseCurrency: string;
  fiscalYearStartMonth: number;
  isSynthetic: boolean;
}

export interface FiscalPeriodDto {
  id: number;
  fiscalYear: number;
  periodNumber: number;
  name: string;
  startDate: string;
  endDate: string;
  status: "open" | "closed";
  /** A locked period is closed permanently. */
  locked: boolean;
  postedEntryCount: number;
}

export interface VarianceDto {
  actual: MoneyDto;
  budget: MoneyDto;
  favorableVariance: MoneyDto;
  favorableVariancePercent: string | null;
  favorable: boolean;
}

export interface DashboardDto {
  organization: OrganizationDto;
  period: FiscalPeriodDto;
  ytdLabel: string;
  summary: {
    revenuePeriod: MoneyDto;
    expensesPeriod: MoneyDto;
    changeInNetAssetsPeriod: MoneyDto;
    revenueYtd: VarianceDto;
    expensesYtd: VarianceDto;
    changeInNetAssetsYtd: VarianceDto;
    cashBalance: MoneyDto;
    operatingMarginYtdPercent: string | null;
  };
  trialBalance: {
    totalDebits: MoneyDto;
    totalCredits: MoneyDto;
    difference: MoneyDto;
    balanced: boolean;
  };
  /** `code` is null for the Unassigned row (activity with no department). */
  departments: { code: string | null; name: string; revenue: VarianceDto; expenses: VarianceDto }[];
  accounts: { code: string; name: string; accountType: "revenue" | "expense"; variance: VarianceDto }[];
  /** `code` and `restriction` are null for the Unassigned row (activity with no fund). */
  funds: {
    code: string | null;
    name: string;
    restriction: "without_donor_restrictions" | "with_donor_restrictions" | null;
    revenue: MoneyDto;
    expenses: MoneyDto;
    net: MoneyDto;
  }[];
  trend: {
    periodId: number;
    name: string;
    periodNumber: number;
    revenue: MoneyDto;
    expenses: MoneyDto;
    budgetRevenue: MoneyDto;
    budgetExpenses: MoneyDto;
    hasActuals: boolean;
  }[];
  activity: {
    postedEntriesPeriod: number;
    postedEntriesYtd: number;
    journalLinesYtd: number;
    budgetVersion: string | null;
  };
}

export interface AuditEventDto {
  id: number;
  organizationId: number | null;
  organizationName: string | null;
  occurredAt: string;
  actor: string;
  action: string;
  entityType: string | null;
  entityId: number | null;
  detail: unknown;
  /** Who wrote the event, once sealed into the audit chain; null if not sealed yet. */
  provenance: "app" | "legacy" | "external" | null;
}

export interface ImportBatchDto {
  id: number;
  originalFilename: string;
  sourceType: string;
  status: string;
  rowCount: number;
  errorCount: number;
  createdAt: string;
}

export interface MigrationReport {
  fromVersion: number;
  toVersion: number;
  applied: number[];
  backupPath: string | null;
}

export interface AppInfoDto {
  version: string;
  databasePath: string;
  schemaVersion: number;
  latestSchemaVersion: number;
  migration: MigrationReport | null;
  sqliteVersion: string;
  auditChain: AuditChainReport;
}

/** Result of recomputing the audit hash chain (backend `audit::verify_chain`). */
export interface AuditChainReport {
  /** verified: all sealed by FinanceCore, all hashes correct. attention: hashes correct, but
   * some events were written by another program. broken: sealed history was altered. */
  status: "verified" | "attention" | "broken";
  events: number;
  app: number;
  legacy: number;
  external: number;
  unsealed: number;
  /** Posted entries and adopted budgets whose content seal matches the current rows. */
  recordsSealed: number;
  /** Of those, records posted or adopted by another program. */
  recordsOutside: number;
  /** Posted entries and adopted budgets without a content seal yet. */
  recordsUnsealed: number;
  /** "<event id>:<hash>" of the newest sealed event; record it outside this computer. */
  checkpoint: string | null;
  problem: string | null;
}

export interface CheckpointResult {
  matches: boolean;
  message: string;
}

export interface DemoLoadReport {
  created: string[];
  alreadyPresent: string[];
}

export type ThemeSetting = "light" | "dark" | "system";

export interface Settings {
  theme: ThemeSetting;
  sidebar_collapsed: "true" | "false";
  selected_organization_id: string;
}

export interface ApiError {
  kind: string;
  message: string;
}
