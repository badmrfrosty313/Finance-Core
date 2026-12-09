import { useState, type SyntheticEvent } from "react";
import { errorMessage, type Api } from "../lib/api";
import { useAuditChain } from "../lib/useAuditChain";
import type { AuditChainReport, CheckpointResult } from "../lib/types";
import { Badge, ErrorNotice, Panel } from "./ui";

const STATUS: Record<
  AuditChainReport["status"],
  { tone: "positive" | "warning" | "negative"; label: string }
> = {
  verified: { tone: "positive", label: "Verified" },
  attention: { tone: "warning", label: "Needs attention" },
  broken: { tone: "negative", label: "Tampering detected" },
};

/** Banner for the Audit view and the app shell; renders nothing while the chain is verified. */
export function AuditChainNotice({ report }: { report: AuditChainReport | null }) {
  if (!report || report.status === "verified") return null;
  const title =
    report.status === "broken"
      ? "Audit trail tampering detected"
      : "Audit trail contains events not written by FinanceCore";
  return <ErrorNotice title={title} message={report.problem ?? ""} />;
}

export function AuditIntegrityPanel({ api }: { api: Api }) {
  const { report, error } = useAuditChain(api);
  const [checkpoint, setCheckpoint] = useState("");
  const [result, setResult] = useState<CheckpointResult | null>(null);
  const [checkError, setCheckError] = useState<string | null>(null);

  const check = (event: SyntheticEvent) => {
    event.preventDefault();
    setResult(null);
    setCheckError(null);
    api.verifyAuditCheckpoint(checkpoint).then(setResult, (err: unknown) => {
      setCheckError(errorMessage(err));
    });
  };

  return (
    <Panel
      title="Audit trail integrity"
      subtitle="Every audit event is sealed with a SHA-256 hash chain when it is recorded. The chain is recomputed each time this page opens."
    >
      {error ? <ErrorNotice title="Integrity check unavailable" message={error} /> : null}
      {report ? (
        <>
          <dl className="stat-list">
            <div>
              <dt>Status</dt>
              <dd>
                <Badge tone={STATUS[report.status].tone}>{STATUS[report.status].label}</Badge>
              </dd>
            </div>
            <div>
              <dt>Sealed events</dt>
              <dd>
                {report.app} by FinanceCore
                {report.legacy > 0 ? `, ${String(report.legacy)} from before the chain existed` : ""}
                {report.external > 0 ? `, ${String(report.external)} written by another program` : ""}
                {report.unsealed > 0 ? `; ${String(report.unsealed)} not sealed` : ""}
              </dd>
            </div>
            <div>
              <dt>Sealed entries and budgets</dt>
              <dd>
                {report.recordsSealed} unchanged since posting or adoption
                {report.recordsOutside > 0
                  ? `, ${String(report.recordsOutside)} posted or adopted by another program`
                  : ""}
                {report.recordsUnsealed > 0 ? `; ${String(report.recordsUnsealed)} not sealed` : ""}
              </dd>
            </div>
          </dl>
          {report.status !== "verified" && report.problem ? (
            <p className="form-message" role="alert">
              {report.problem}
            </p>
          ) : null}
          <label className="field-stacked">
            <span>Current checkpoint</span>
            <input
              type="text"
              readOnly
              value={report.checkpoint ?? "No events yet"}
              onFocus={(e) => {
                e.target.select();
              }}
              aria-describedby="checkpoint-help"
            />
          </label>
          <p id="checkpoint-help" className="muted">
            Copy this checkpoint somewhere outside this computer, such as a printed report or an email to your
            auditor. Checking it later proves that the audit history up to that event is unchanged, even if
            someone with access to the database file rebuilt the chain.
          </p>
        </>
      ) : null}
      <form className="inline-form" onSubmit={check}>
        <label className="field-stacked">
          <span>Check a recorded checkpoint</span>
          <input
            type="text"
            value={checkpoint}
            maxLength={100}
            placeholder="1234:9f86d081…"
            onChange={(e) => {
              setCheckpoint(e.target.value);
            }}
          />
        </label>
        <button type="submit" className="button" disabled={checkpoint.trim() === ""}>
          Check
        </button>
      </form>
      {result ? (
        <p className="form-message" role={result.matches ? "status" : "alert"}>
          {result.message}
        </p>
      ) : null}
      {checkError ? (
        <p className="form-message" role="alert">
          {checkError}
        </p>
      ) : null}
    </Panel>
  );
}
