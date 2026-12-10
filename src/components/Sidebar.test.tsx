import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { Sidebar } from "./Sidebar";

describe("Sidebar", () => {
  it("lists workspace views and all six modules marked as planned", () => {
    render(
      <Sidebar collapsed={false} current={{ kind: "dashboard" }} onNavigate={vi.fn()} onToggle={vi.fn()} />,
    );
    expect(screen.getByRole("button", { name: "Dashboard" })).toHaveAttribute("aria-current", "page");
    for (const name of [
      "LedgerBridge",
      "VarianceDesk",
      "GrantForge",
      "AuditForge",
      "TreasuryForge",
      "ClinicalFinance",
    ]) {
      expect(screen.getByRole("button", { name: `${name} (planned)` })).toBeInTheDocument();
    }
    expect(screen.getAllByText("Planned")).toHaveLength(6);
  });

  it("navigates and toggles collapse", async () => {
    const onNavigate = vi.fn();
    const onToggle = vi.fn();
    const user = userEvent.setup();
    render(
      <Sidebar
        collapsed={false}
        current={{ kind: "dashboard" }}
        onNavigate={onNavigate}
        onToggle={onToggle}
      />,
    );
    await user.click(screen.getByRole("button", { name: "Audit Activity" }));
    expect(onNavigate).toHaveBeenCalledWith({ kind: "audit" });
    await user.click(screen.getByRole("button", { name: /GrantForge/ }));
    expect(onNavigate).toHaveBeenCalledWith({ kind: "module", id: "grantforge" });
    await user.click(screen.getByRole("button", { name: "Collapse sidebar" }));
    expect(onToggle).toHaveBeenCalledOnce();
  });

  it("exposes the collapsed state", () => {
    render(<Sidebar collapsed current={{ kind: "settings" }} onNavigate={vi.fn()} onToggle={vi.fn()} />);
    expect(screen.getByRole("navigation", { name: "Primary" })).toHaveClass("collapsed");
    expect(screen.getByRole("button", { name: "Expand sidebar" })).toHaveAttribute("aria-expanded", "false");
  });
});
