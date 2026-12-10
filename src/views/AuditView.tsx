import { useEffect, useMemo, useState } from "react";
import { errorMessage, type Api } from "../lib/api";
import type { AuditEventDto } from "../lib/types";
import { AuditChainNotice } from "../components/AuditIntegrity";
import { useAuditChain } from "../lib/useAuditChain";
import { Badge, EmptyState, ErrorNotice, Panel } from "../components/ui";

function describe(event: AuditEventDto): string {
  if (event.entityType && event.entityId !== null) return `${event.entityType} #${event.entityId}`;
  if (event.detail && typeof event.detail === "object" && Object.keys(event.detail).length > 0) {
    return JSON.stringify(event.detail);
  }
  return "";
}

export function AuditView({ api, organizationId }: { api: Api; organizationId: number | null }) {
  const [events, setEvents] = useState<AuditEventDto[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [action, setAction] = useState<string>("");
  const chain = useAuditChain(api);

  useEffect(() => {
    let cancelled = false;
    api.listAuditEvents(organizationId, 500).then(
      (rows) => {
        if (!cancelled) setEvents(rows);
      },
      (err: unknown) => {
        if (!cancelled) setError(errorMessage(err));
      },
    );
    return () => {
      cancelled = true;
    };
  }, [api, organizationId]);

  const actions = useMemo(() => [...new Set((events ?? []).map((e) => e.action))].sort(), [events]);
  const visible = (events ?? []).filter((e) => action === "" || e.action === action);

  return (
    <Panel
      title="Audit activity"
      subtitle="Append-only record of changes. Shows the selected organization and application-level events, newest first (latest 500)."
      actions={
        <label className="field-inline">
          <span>Action</span>
          <select
            value={action}
            onChange={(e) => {
              setAction(e.target.value);
            }}
          >
            <option value="">All actions</option>
            {actions.map((a) => (
              <option key={a} value={a}>
                {a}
              </option>
            ))}
          </select>
        </label>
      }
    >
      <AuditChainNotice report={chain.report} />
      {error ? <ErrorNotice title="Audit trail unavailable" message={error} /> : null}
      {events && visible.length === 0 ? <EmptyState title="No audit events" /> : null}
      {visible.length > 0 ? (
        <table className="data-table compact">
          <thead>
            <tr>
              <th scope="col">Time (UTC)</th>
              <th scope="col">Action</th>
              <th scope="col">Actor</th>
              <th scope="col">Organization</th>
              <th scope="col">Subject</th>
            </tr>
          </thead>
          <tbody>
            {visible.map((e) => (
              <tr key={e.id}>
                <td className="numeric nowrap">{e.occurredAt.replace("T", " ").replace("Z", "")}</td>
                <td>
                  <code>{e.action}</code>
                  {e.provenance === "external" ? (
                    <>
                      {" "}
                      <Badge tone="negative">Written outside FinanceCore</Badge>
                    </>
                  ) : null}
                  {e.provenance === null ? (
                    <>
                      {" "}
                      <Badge tone="warning">Not sealed</Badge>
                    </>
                  ) : null}
                </td>
                <td>{e.actor}</td>
                <td>{e.organizationName ?? "Application"}</td>
                <td className="truncate">{describe(e)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : null}
    </Panel>
  );
}
