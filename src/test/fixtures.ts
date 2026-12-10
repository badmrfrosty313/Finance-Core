import { vi } from "vitest";
import type { Api } from "../lib/api";
import type {
  AuditChainReport,
  DashboardDto,
  FiscalPeriodDto,
  MoneyDto,
  OrganizationDto,
  VarianceDto,
} from "../lib/types";

// Synthetic test fixtures only.

export const usd = (amount: string): MoneyDto => ({ amount, currency: "USD" });

export const variance = (actual: string, budget: string, fav: string, pct: string | null): VarianceDto => ({
  actual: usd(actual),
  budget: usd(budget),
  favorableVariance: usd(fav),
  favorableVariancePercent: pct,
  favorable: !fav.startsWith("-"),
});

export const organization: OrganizationDto = {
  id: 1,
  code: "TEST-DEMO",
  name: "Test Organization (Synthetic Demo)",
  baseCurrency: "USD",
  fiscalYearStartMonth: 7,
  isSynthetic: true,
};

export const periods: FiscalPeriodDto[] = [
  {
    id: 11,
    fiscalYear: 2026,
    periodNumber: 1,
    name: "Jul 2025",
    startDate: "2025-07-01",
    endDate: "2025-07-31",
    status: "open",
    locked: false,
    postedEntryCount: 12,
  },
  {
    id: 12,
    fiscalYear: 2026,
    periodNumber: 2,
    name: "Aug 2025",
    startDate: "2025-08-01",
    endDate: "2025-08-31",
    status: "open",
    locked: false,
    postedEntryCount: 0,
  },
];

export const dashboard: DashboardDto = {
  organization,
  period: periods[0] as FiscalPeriodDto,
  ytdLabel: "FY2026 through Jul 2025",
  summary: {
    revenuePeriod: usd("82000.00"),
    expensesPeriod: usd("79500.50"),
    changeInNetAssetsPeriod: usd("2499.50"),
    revenueYtd: variance("82000.00", "80000.00", "2000.00", "2.5"),
    expensesYtd: variance("79500.50", "78000.00", "-1500.50", "-1.9"),
    changeInNetAssetsYtd: variance("2499.50", "2000.00", "499.50", "25.0"),
    cashBalance: usd("451234.56"),
    operatingMarginYtdPercent: "3.0",
  },
  trialBalance: {
    totalDebits: usd("700000.00"),
    totalCredits: usd("700000.00"),
    difference: usd("0.00"),
    balanced: true,
  },
  departments: [
    {
      code: "ADM",
      name: "Administration & Finance",
      revenue: variance("0.00", "0.00", "0.00", null),
      expenses: variance("12000.00", "11500.00", "-500.00", "-4.3"),
    },
  ],
  accounts: [
    {
      code: "4000",
      name: "Individual Contributions",
      accountType: "revenue",
      variance: variance("35420.00", "40000.00", "-4580.00", "-11.5"),
    },
    {
      code: "5000",
      name: "Salaries & Wages",
      accountType: "expense",
      variance: variance("46000.00", "46000.00", "0.00", "0.0"),
    },
  ],
  funds: [
    {
      code: "GEN",
      name: "General Operating Fund",
      restriction: "without_donor_restrictions",
      revenue: usd("60000.00"),
      expenses: usd("62000.00"),
      net: usd("-2000.00"),
    },
  ],
  trend: [
    {
      periodId: 11,
      name: "Jul 2025",
      periodNumber: 1,
      revenue: usd("82000.00"),
      expenses: usd("79500.50"),
      budgetRevenue: usd("80000.00"),
      budgetExpenses: usd("78000.00"),
      hasActuals: true,
    },
  ],
  activity: {
    postedEntriesPeriod: 12,
    postedEntriesYtd: 12,
    journalLinesYtd: 40,
    budgetVersion: "FY2026 Adopted Budget",
  },
};

export const CHECKPOINT = `357:${"ab".repeat(32)}`;

export const verifiedChain: AuditChainReport = {
  status: "verified",
  events: 709,
  app: 353,
  legacy: 356,
  external: 0,
  unsealed: 0,
  recordsSealed: 352,
  recordsOutside: 0,
  recordsUnsealed: 0,
  checkpoint: CHECKPOINT,
  problem: null,
};

export function mockApi(overrides: Partial<Api> = {}): Api {
  return {
    appInfo: vi.fn().mockResolvedValue({
      version: "0.1.0",
      databasePath: "C:\\test\\financecore.sqlite3",
      schemaVersion: 5,
      latestSchemaVersion: 5,
      migration: { fromVersion: 5, toVersion: 5, applied: [], backupPath: null },
      sqliteVersion: "3.50.0",
      auditChain: verifiedChain,
    }),
    listOrganizations: vi.fn().mockResolvedValue([organization]),
    listFiscalPeriods: vi.fn().mockResolvedValue(periods),
    getDashboard: vi.fn().mockResolvedValue(dashboard),
    loadDemoData: vi.fn().mockResolvedValue({ created: [], alreadyPresent: [organization.name] }),
    listAuditEvents: vi.fn().mockResolvedValue([]),
    listImportBatches: vi.fn().mockResolvedValue([]),
    getSettings: vi
      .fn()
      .mockResolvedValue({ theme: "light", sidebar_collapsed: "false", selected_organization_id: "" }),
    updateSetting: vi.fn().mockResolvedValue(undefined),
    verifyAuditCheckpoint: vi.fn().mockResolvedValue({
      matches: true,
      message: "Checkpoint confirmed: the audit history up to event #357 is unchanged.",
    }),
    ...overrides,
  };
}
