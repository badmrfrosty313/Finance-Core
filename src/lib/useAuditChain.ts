import { useEffect, useState } from "react";
import { errorMessage, type Api } from "./api";
import type { AuditChainReport } from "./types";

/** Loads the current audit-chain report (recomputed by the backend on each call). */
export function useAuditChain(api: Api): { report: AuditChainReport | null; error: string | null } {
  const [report, setReport] = useState<AuditChainReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    api.appInfo().then(
      (info) => {
        if (!cancelled) setReport(info.auditChain);
      },
      (err: unknown) => {
        if (!cancelled) setError(errorMessage(err));
      },
    );
    return () => {
      cancelled = true;
    };
  }, [api]);
  return { report, error };
}
