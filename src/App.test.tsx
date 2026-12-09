import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App } from "./App";
import { BackendUnavailableError } from "./lib/api";
import { mockApi, organization } from "./test/fixtures";

describe("App shell", () => {
  it("loads organizations, selects the latest active period, and shows the dashboard", async () => {
    const api = mockApi();
    render(<App api={api} />);
    expect(await screen.findByRole("group", { name: "Revenue, year to date" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 1, name: "Dashboard" })).toBeInTheDocument();
    expect(screen.getByLabelText("Organization")).toHaveValue(String(organization.id));
    // Period 11 has posted entries; period 12 does not.
    expect(screen.getByLabelText("Period")).toHaveValue("11");
    expect(screen.getByText("Synthetic data")).toBeInTheDocument();
  });

  it("navigates to a planned module and labels it unavailable", async () => {
    const user = userEvent.setup();
    render(<App api={mockApi()} />);
    await screen.findByRole("group", { name: "Revenue, year to date" });
    await user.click(screen.getByRole("button", { name: /TreasuryForge/ }));
    expect(screen.getByRole("heading", { level: 1, name: "TreasuryForge" })).toBeInTheDocument();
    expect(screen.getByText("Planned — not yet available")).toBeInTheDocument();
    expect(screen.getByText(/This module has not been implemented/)).toBeInTheDocument();
  });

  it("persists theme and sidebar preferences through the API", async () => {
    const updateSetting = vi.fn().mockResolvedValue(undefined);
    const user = userEvent.setup();
    render(<App api={mockApi({ updateSetting })} />);
    await screen.findByRole("group", { name: "Revenue, year to date" });
    await user.click(screen.getByRole("button", { name: "Switch to dark theme" }));
    expect(updateSetting).toHaveBeenCalledWith("theme", "dark");
    expect(document.documentElement.dataset["theme"]).toBe("dark");
    await user.click(screen.getByRole("button", { name: "Collapse sidebar" }));
    expect(updateSetting).toHaveBeenCalledWith("sidebar_collapsed", "true");
  });

  it("explains when the desktop backend is not running", async () => {
    const api = mockApi({ getSettings: vi.fn().mockRejectedValue(new BackendUnavailableError()) });
    render(<App api={api} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("Desktop backend not running");
  });
});
