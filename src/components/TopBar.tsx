import type { FiscalPeriodDto, OrganizationDto } from "../lib/types";
import { parseId } from "../lib/ids";
import { Icon } from "./Icon";
import { Badge } from "./ui";

export function TopBar({
  title,
  organizations,
  organizationId,
  onOrganizationChange,
  periods,
  periodId,
  onPeriodChange,
  resolvedTheme,
  onToggleTheme,
}: {
  title: string;
  organizations: OrganizationDto[];
  organizationId: number | null;
  onOrganizationChange: (id: number) => void;
  periods: FiscalPeriodDto[];
  periodId: number | null;
  onPeriodChange: (id: number) => void;
  resolvedTheme: "light" | "dark";
  onToggleTheme: () => void;
}) {
  const organization = organizations.find((o) => o.id === organizationId);
  return (
    <header className="topbar">
      <h1 className="topbar-title">{title}</h1>
      <div className="topbar-controls">
        {organization?.isSynthetic ? <Badge tone="warning">Synthetic data</Badge> : null}
        <label className="field-inline">
          <span>Organization</span>
          <select
            value={organizationId ?? ""}
            disabled={organizations.length === 0}
            onChange={(e) => {
              const id = parseId(e.target.value);
              if (id !== null) onOrganizationChange(id);
            }}
          >
            {organizations.length === 0 ? <option value="">No organizations</option> : null}
            {organizations.map((o) => (
              <option key={o.id} value={o.id}>
                {o.name}
              </option>
            ))}
          </select>
        </label>
        <label className="field-inline">
          <span>Period</span>
          <select
            value={periodId ?? ""}
            disabled={periods.length === 0}
            onChange={(e) => {
              const id = parseId(e.target.value);
              if (id !== null) onPeriodChange(id);
            }}
          >
            {periods.length === 0 ? <option value="">—</option> : null}
            {periods.map((p) => (
              <option key={p.id} value={p.id}>
                {`FY${p.fiscalYear} P${String(p.periodNumber).padStart(2, "0")} · ${p.name}`}
                {p.postedEntryCount === 0 ? " (no activity)" : ""}
                {p.locked ? " (locked)" : p.status === "closed" ? " (closed)" : ""}
              </option>
            ))}
          </select>
        </label>
        <button
          type="button"
          className="icon-button"
          onClick={onToggleTheme}
          aria-label={resolvedTheme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
          title={resolvedTheme === "dark" ? "Light theme" : "Dark theme"}
        >
          <Icon name={resolvedTheme === "dark" ? "sun" : "moon"} />
        </button>
      </div>
    </header>
  );
}
