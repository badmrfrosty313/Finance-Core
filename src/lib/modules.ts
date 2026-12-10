export type ModuleId =
  "ledgerbridge" | "variancedesk" | "grantforge" | "auditforge" | "treasuryforge" | "clinicalfinance";

export type ModuleStatus = "planned" | "available";

export interface ModuleDefinition {
  id: ModuleId;
  name: string;
  summary: string;
  capabilities: string[];
  status: ModuleStatus;
  /** What exists today that the module will build on. */
  foundation: string;
}

// No financial module is implemented in Sprint 001. Each entry is shown as
// "Planned" until its sprint delivers working, tested functionality.
export const MODULES: readonly ModuleDefinition[] = [
  {
    id: "ledgerbridge",
    name: "LedgerBridge",
    summary: "Financial reconciliation and transaction matching.",
    capabilities: [
      "Bank and subledger import with row-level provenance",
      "Rule-based and assisted transaction matching",
      "Exception queue with independent review",
    ],
    status: "planned",
    foundation:
      "Import provenance tables (imported files, batches, source rows) exist; no import pipeline yet.",
  },
  {
    id: "variancedesk",
    name: "VarianceDesk",
    summary: "Budget-versus-actual analysis and financial reporting.",
    capabilities: ["Variance drill-down by department, fund, and account", "Management report packages"],
    status: "planned",
    foundation:
      "Budget versions and lines exist; the dashboard already computes favorable variance by department and account.",
  },
  {
    id: "grantforge",
    name: "GrantForge",
    summary: "Grant management and restricted-fund accounting.",
    capabilities: ["Award budgets and burn rates", "Restriction release tracking", "Funder reporting"],
    status: "planned",
    foundation: "Funds carry donor-restriction classification and projects link to funds.",
  },
  {
    id: "auditforge",
    name: "AuditForge",
    summary: "Financial auditing, anomaly detection, and internal controls.",
    capabilities: ["Journal entry testing", "Segregation-of-duties checks", "Control evidence"],
    status: "planned",
    foundation: "Append-only audit trail and database-enforced posting rules exist.",
  },
  {
    id: "treasuryforge",
    name: "TreasuryForge",
    summary: "Cash flow forecasting and scenario modeling.",
    capabilities: ["13-week cash forecast", "Scenario comparison"],
    status: "planned",
    foundation: "Cash accounts are flagged; the dashboard reports cash balance by period.",
  },
  {
    id: "clinicalfinance",
    name: "ClinicalFinance",
    summary: "Healthcare financial and operational analytics.",
    capabilities: ["Payer mix and revenue cycle metrics", "Cost per encounter"],
    status: "planned",
    foundation: "None yet beyond the shared ledger and reporting engine.",
  },
];

export function findModule(id: ModuleId): ModuleDefinition {
  const found = MODULES.find((m) => m.id === id);
  if (!found) throw new Error(`Unknown module ${id}`);
  return found;
}
