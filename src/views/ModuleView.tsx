import type { ModuleDefinition } from "../lib/modules";
import { Badge, Panel } from "../components/ui";

export function ModuleView({ module }: { module: ModuleDefinition }) {
  return (
    <div className="module-view">
      <Panel
        title={module.name}
        subtitle={module.summary}
        actions={
          <Badge tone="info">
            {module.status === "planned" ? "Planned — not yet available" : "Available"}
          </Badge>
        }
      >
        <p className="module-notice">
          This module has not been implemented. No {module.name} calculations, imports, or reports run in this
          version of FinanceCore.
        </p>
        <h3 className="section-heading">Planned capabilities</h3>
        <ul className="plain-list">
          {module.capabilities.map((c) => (
            <li key={c}>{c}</li>
          ))}
        </ul>
        <h3 className="section-heading">Current foundation</h3>
        <p>{module.foundation}</p>
      </Panel>
    </div>
  );
}
