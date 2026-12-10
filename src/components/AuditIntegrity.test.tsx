import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { AuditView } from "../views/AuditView";
import { AuditIntegrityPanel } from "./AuditIntegrity";
import type { AppInfoDto, AuditChainReport, AuditEventDto } from "../lib/types";
import { CHECKPOINT, mockApi, verifiedChain } from "../test/fixtures";

async function infoWith(chain: AuditChainReport): Promise<AppInfoDto> {
  const info = await mockApi().appInfo();
  return { ...info, auditChain: chain };
}

const event = (id: number, provenance: AuditEventDto["provenance"]): AuditEventDto => ({
  id,
  organizationId: null,
  organizationName: null,
  occurredAt: "2026-12-09T12:00:00.000Z",
  actor: "local-user",
  action: `test.event_${String(id)}`,
  entityType: null,
  entityId: null,
  detail: {},
  provenance,
});

describe("Audit trail integrity", () => {
  it("shows a verified chain, its checkpoint, and checks a recorded checkpoint", async () => {
    const verifyAuditCheckpoint = vi.fn().mockResolvedValue({
      matches: false,
      message: "Checkpoint does NOT match: the audit history up to event #12 was changed or rebuilt.",
    });
    const user = userEvent.setup();
    render(<AuditIntegrityPanel api={mockApi({ verifyAuditCheckpoint })} />);
    expect(await screen.findByText("Verified")).toBeInTheDocument();
    expect(screen.getByText(/353 by FinanceCore, 356 from before the chain existed/)).toBeInTheDocument();
    expect(screen.getByText(/352 unchanged since posting or adoption/)).toBeInTheDocument();
    expect(screen.getByLabelText("Current checkpoint")).toHaveValue(CHECKPOINT);

    await user.type(screen.getByLabelText("Check a recorded checkpoint"), `12:${"cd".repeat(32)}`);
    await user.click(screen.getByRole("button", { name: "Check" }));
    expect(verifyAuditCheckpoint).toHaveBeenCalledWith(`12:${"cd".repeat(32)}`);
    expect(await screen.findByRole("alert")).toHaveTextContent("does NOT match");
  });

  it("reports tampering in the panel, the audit view and the app shell", async () => {
    const broken: AuditChainReport = {
      ...verifiedChain,
      status: "broken",
      problem: "audit event #42 no longer matches its seal: it was changed after it was recorded",
    };
    const api = mockApi({ appInfo: vi.fn().mockResolvedValue(await infoWith(broken)) });
    const { unmount } = render(<AuditIntegrityPanel api={api} />);
    expect(await screen.findByText("Tampering detected")).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent("#42 no longer matches");
    unmount();

    render(<App api={api} />);
    expect(await screen.findByText("Audit trail tampering detected")).toBeInTheDocument();
  });

  it("labels events written outside FinanceCore", async () => {
    const attention: AuditChainReport = {
      ...verifiedChain,
      status: "attention",
      external: 1,
      problem: "1 audit event(s) were written by another program",
    };
    const api = mockApi({
      appInfo: vi.fn().mockResolvedValue(await infoWith(attention)),
      listAuditEvents: vi.fn().mockResolvedValue([event(3, "external"), event(2, "app"), event(1, null)]),
    });
    render(<AuditView api={api} organizationId={null} />);
    expect(
      await screen.findByText("Audit trail contains events not written by FinanceCore"),
    ).toBeInTheDocument();
    expect(screen.getByText("Written outside FinanceCore").closest("tr")).toHaveTextContent("test.event_3");
    expect(screen.getByText("Not sealed").closest("tr")).toHaveTextContent("test.event_1");
    expect(screen.getAllByRole("row")).toHaveLength(4);
  });
});
