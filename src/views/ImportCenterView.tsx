import { useEffect, useState } from "react";
import { errorMessage, type Api } from "../lib/api";
import type { ImportBatchDto } from "../lib/types";
import { Badge, EmptyState, ErrorNotice, Panel } from "../components/ui";

const PLANNED_SOURCES = [
  ["General ledger detail", "CSV, XLSX"],
  ["Budget", "CSV, XLSX"],
  ["Bank statement", "CSV, OFX"],
  ["Chart of accounts", "CSV, XLSX"],
] as const;

export function ImportCenterView({ api, organizationId }: { api: Api; organizationId: number | null }) {
  const [batches, setBatches] = useState<ImportBatchDto[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (organizationId === null) return;
    let cancelled = false;
    api.listImportBatches(organizationId).then(
      (rows) => {
        if (!cancelled) setBatches(rows);
      },
      (err: unknown) => {
        if (!cancelled) setError(errorMessage(err));
      },
    );
    return () => {
      cancelled = true;
    };
  }, [api, organizationId]);

  return (
    <div className="stack">
      <div className="notice notice-info" role="note">
        <div>
          <strong>File import is not available yet.</strong>
          <p>
            The database already records imported files, import batches, and original source rows for lineage.
            The validation and import pipeline is planned for a later sprint. Files never leave this computer.
          </p>
        </div>
      </div>

      <Panel title="Import history" subtitle="Batches recorded for the selected organization">
        {error ? <ErrorNotice title="Import history unavailable" message={error} /> : null}
        {organizationId === null ? (
          <EmptyState title="Select an organization" />
        ) : batches && batches.length > 0 ? (
          <table className="data-table">
            <thead>
              <tr>
                <th scope="col">File</th>
                <th scope="col">Type</th>
                <th scope="col">Status</th>
                <th scope="col" className="num">
                  Rows
                </th>
                <th scope="col" className="num">
                  Errors
                </th>
                <th scope="col">Received</th>
              </tr>
            </thead>
            <tbody>
              {batches.map((b) => (
                <tr key={b.id}>
                  <th scope="row">{b.originalFilename}</th>
                  <td>{b.sourceType}</td>
                  <td>{b.status}</td>
                  <td className="num numeric">{b.rowCount}</td>
                  <td className="num numeric">{b.errorCount}</td>
                  <td>{b.createdAt}</td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : batches ? (
          <EmptyState title="No imports recorded">
            <p>Demonstration data was generated directly and is tagged with origin “synthetic”.</p>
          </EmptyState>
        ) : null}
      </Panel>

      <Panel title="Planned import sources">
        <table className="data-table compact">
          <thead>
            <tr>
              <th scope="col">Source</th>
              <th scope="col">Formats</th>
              <th scope="col">Status</th>
            </tr>
          </thead>
          <tbody>
            {PLANNED_SOURCES.map(([source, formats]) => (
              <tr key={source}>
                <th scope="row">{source}</th>
                <td>{formats}</td>
                <td>
                  <Badge tone="info">Planned</Badge>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </Panel>
    </div>
  );
}
