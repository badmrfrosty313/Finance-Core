import type { ReactNode } from "react";
import { formatMoney, formatPercent } from "../lib/money";
import type { MoneyDto, VarianceDto } from "../lib/types";
import { Icon } from "./Icon";

export function Panel({
  title,
  subtitle,
  actions,
  children,
  className,
}: {
  title: string;
  subtitle?: string;
  actions?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section className={`panel${className ? ` ${className}` : ""}`} aria-label={title}>
      <header className="panel-header">
        <div>
          <h2 className="panel-title">{title}</h2>
          {subtitle ? <p className="panel-subtitle">{subtitle}</p> : null}
        </div>
        {actions ? <div className="panel-actions">{actions}</div> : null}
      </header>
      <div className="panel-body">{children}</div>
    </section>
  );
}

export type BadgeTone = "neutral" | "info" | "positive" | "negative" | "warning";

export function Badge({ tone = "neutral", children }: { tone?: BadgeTone; children: ReactNode }) {
  return <span className={`badge badge-${tone}`}>{children}</span>;
}

export function EmptyState({
  title,
  children,
  action,
}: {
  title: string;
  children?: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className="empty-state" role="status">
      <h3>{title}</h3>
      {children ? <div className="empty-state-body">{children}</div> : null}
      {action ? <div className="empty-state-action">{action}</div> : null}
    </div>
  );
}

export function ErrorNotice({ title, message }: { title: string; message: string }) {
  return (
    <div className="notice notice-error" role="alert">
      <Icon name="alert" />
      <div>
        <strong>{title}</strong>
        <p>{message}</p>
      </div>
    </div>
  );
}

/** Favorable variance with sign, percent, and a text cue (not color alone). */
export function VarianceText({ variance }: { variance: VarianceDto }) {
  const tone = variance.favorable ? "positive" : "negative";
  return (
    <span className={`variance variance-${tone}`}>
      <span className="sr-only">{variance.favorable ? "Favorable: " : "Unfavorable: "}</span>
      {formatMoney(variance.favorableVariance, { signed: true, wholeUnits: true })}
      <span className="variance-percent">{formatPercent(variance.favorableVariancePercent, true)}</span>
    </span>
  );
}

export function KpiTile({
  label,
  value,
  caption,
  variance,
}: {
  label: string;
  value: MoneyDto;
  caption?: string;
  variance?: VarianceDto;
}) {
  return (
    <div className="kpi" role="group" aria-label={label}>
      <div className="kpi-label">{label}</div>
      <div className="kpi-value numeric">{formatMoney(value, { wholeUnits: true })}</div>
      <div className="kpi-meta">
        {variance ? (
          <>
            <span className="kpi-budget">Budget {formatMoney(variance.budget, { wholeUnits: true })}</span>
            <VarianceText variance={variance} />
          </>
        ) : (
          <span className="kpi-budget">{caption}</span>
        )}
      </div>
    </div>
  );
}
