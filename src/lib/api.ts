import { invoke, isTauri } from "@tauri-apps/api/core";
import type {
  ApiError,
  AppInfoDto,
  AuditEventDto,
  CheckpointResult,
  DashboardDto,
  DemoLoadReport,
  FiscalPeriodDto,
  ImportBatchDto,
  OrganizationDto,
  Settings,
} from "./types";

/** Typed wrappers for the backend commands. All data access goes through here. */
export interface Api {
  appInfo(): Promise<AppInfoDto>;
  listOrganizations(): Promise<OrganizationDto[]>;
  listFiscalPeriods(organizationId: number): Promise<FiscalPeriodDto[]>;
  getDashboard(organizationId: number, periodId: number): Promise<DashboardDto>;
  loadDemoData(): Promise<DemoLoadReport>;
  listAuditEvents(organizationId: number | null, limit?: number): Promise<AuditEventDto[]>;
  listImportBatches(organizationId: number): Promise<ImportBatchDto[]>;
  getSettings(): Promise<Settings>;
  updateSetting(key: keyof Settings, value: string): Promise<void>;
  verifyAuditCheckpoint(checkpoint: string): Promise<CheckpointResult>;
}

export class BackendUnavailableError extends Error {
  constructor() {
    super(
      "The FinanceCore desktop backend is not available. Start the app with `npm run app:dev` instead of a plain browser.",
    );
    this.name = "BackendUnavailableError";
  }
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri()) {
    throw new BackendUnavailableError();
  }
  return invoke<T>(command, args);
}

export const tauriApi: Api = {
  appInfo: () => call("app_info"),
  listOrganizations: () => call("list_organizations"),
  listFiscalPeriods: (organizationId) => call("list_fiscal_periods", { organizationId }),
  getDashboard: (organizationId, periodId) => call("get_dashboard", { organizationId, periodId }),
  loadDemoData: () => call("load_demo_data"),
  listAuditEvents: (organizationId, limit = 200) => call("list_audit_events", { organizationId, limit }),
  listImportBatches: (organizationId) => call("list_import_batches", { organizationId }),
  getSettings: () => call("get_settings"),
  updateSetting: (key, value) => call("update_setting", { key, value }),
  verifyAuditCheckpoint: (checkpoint) => call("verify_audit_checkpoint", { checkpoint }),
};

function isApiError(value: unknown): value is ApiError {
  return (
    typeof value === "object" && value !== null && "message" in value && typeof value.message === "string"
  );
}

export function errorMessage(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (isApiError(error)) return error.message;
  if (typeof error === "string") return error;
  return "An unexpected error occurred.";
}
