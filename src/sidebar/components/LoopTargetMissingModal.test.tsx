// @vitest-environment jsdom
import { render } from "solid-js/web";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { UnresolvedLoopTarget } from "../../shared/types";
import { click, waitFor } from "../../shared/testing/ui-harness";
import LoopTargetMissingModal from "./LoopTargetMissingModal";

const projectPath = "C:\\Project";

function alert(overrides: Partial<UnresolvedLoopTarget> = {}): UnresolvedLoopTarget {
  return {
    projectPath,
    loopId: "daily-release",
    loopName: "Daily release",
    workgroup: "room-29-git-npm-expert-team",
    error: "Room 'room-29-git-npm-expert-team' not found in project C:\\Project",
    ...overrides,
  };
}

function byTestId<T extends HTMLElement = HTMLElement>(testId: string): T {
  const element = document.querySelector<T>(`[data-ac-testid="${testId}"]`);
  if (!element) throw new Error(`Missing ${testId}`);
  return element;
}

function mount(props: {
  alerts: UnresolvedLoopTarget[];
  openErrors?: Record<string, string>;
  busyLoopId?: string | null;
  onOpenConfig?: (a: UnresolvedLoopTarget) => void;
  onDisable?: (a: UnresolvedLoopTarget) => void;
  onDismiss?: () => void;
}): () => void {
  const root = document.createElement("div");
  document.body.appendChild(root);
  return render(
    () => (
      <LoopTargetMissingModal
        alerts={props.alerts}
        openErrors={props.openErrors ?? {}}
        busyLoopId={props.busyLoopId ?? null}
        onOpenConfig={props.onOpenConfig ?? (() => {})}
        onDisable={props.onDisable ?? (() => {})}
        onDismiss={props.onDismiss ?? (() => {})}
      />
    ),
    root,
  );
}

describe("LoopTargetMissingModal", () => {
  let dispose: (() => void) | null = null;

  afterEach(() => {
    dispose?.();
    dispose = null;
    document.body.replaceChildren();
  });

  it("renders one row per alert with the Loop name, room and the verbatim error", async () => {
    const second = alert({
      loopId: "weekly-report",
      loopName: "Weekly report",
      workgroup: "room-3-missing",
      error: "Room 'room-3-missing' has no identity-verified orchestrator",
    });
    dispose = mount({ alerts: [alert(), second] });

    await waitFor(() => expect(byTestId("loopTargetMissing.modal")).toBeTruthy());
    const text = byTestId("loopTargetMissing.modal").textContent ?? "";
    expect(text).toContain("Daily release");
    expect(text).toContain("room-29-git-npm-expert-team");
    expect(text).toContain(projectPath);
    expect(text).toContain(alert().error);
    expect(text).toContain("Weekly report");
    expect(text).toContain(second.error);
    expect(byTestId("loopTargetMissing.open.daily-release")).toBeTruthy();
    expect(byTestId("loopTargetMissing.open.weekly-report")).toBeTruthy();
  });

  it("renders a non-empty openErrors entry as an error line in that row", async () => {
    dispose = mount({
      alerts: [alert(), alert({ loopId: "other", loopName: "Other" })],
      openErrors: { "daily-release": "Open the project, then try again." },
    });

    await waitFor(() => expect(byTestId("loopTargetMissing.modal")).toBeTruthy());
    const errors = document.querySelectorAll(".new-agent-error");
    expect(errors).toHaveLength(1);
    expect(errors[0].textContent).toContain("Open the project, then try again.");
  });

  it("dismisses on the dismiss button, the overlay click and Escape", async () => {
    const onDismiss = vi.fn();
    dispose = mount({ alerts: [alert()], onDismiss });

    await waitFor(() => expect(byTestId("loopTargetMissing.dismiss")).toBeTruthy());
    click(byTestId("loopTargetMissing.dismiss"));
    expect(onDismiss).toHaveBeenCalledTimes(1);

    click(byTestId("loopTargetMissing.overlay"));
    expect(onDismiss).toHaveBeenCalledTimes(2);

    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    expect(onDismiss).toHaveBeenCalledTimes(3);
  });

  it("dismisses once on Escape from the overlay and from inside the dialog", async () => {
    const onDismiss = vi.fn();
    dispose = mount({ alerts: [alert()], onDismiss });

    await waitFor(() => expect(byTestId("loopTargetMissing.overlay")).toBeTruthy());

    byTestId("loopTargetMissing.overlay").dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
    );
    expect(onDismiss).toHaveBeenCalledTimes(1);

    byTestId("loopTargetMissing.dismiss").dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
    );
    expect(onDismiss).toHaveBeenCalledTimes(2);

    byTestId("loopTargetMissing.overlay").dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", bubbles: true }),
    );
    expect(onDismiss).toHaveBeenCalledTimes(2);
  });

  // T-C3/T-C4 share the open-button cases: same row wiring.
  it.each([
    ["open", "onOpenConfig"],
    ["disable", "onDisable"],
  ] as const)("the %s button calls %s once with that row's alert", async (action, handler) => {
    const callback = vi.fn();
    dispose = mount({ alerts: [alert()], [handler]: callback });

    await waitFor(() => expect(byTestId(`loopTargetMissing.${action}.daily-release`)).toBeTruthy());
    click(byTestId(`loopTargetMissing.${action}.daily-release`));

    expect(callback).toHaveBeenCalledTimes(1);
    expect(callback.mock.calls[0][0]).toEqual(alert());
  });

  it.each(["open", "disable"])("disables only the busy row's %s button", async (action) => {
    dispose = mount({
      alerts: [alert(), alert({ loopId: "other", loopName: "Other" })],
      busyLoopId: "daily-release",
    });

    await waitFor(() => expect(byTestId("loopTargetMissing.modal")).toBeTruthy());
    expect(
      byTestId<HTMLButtonElement>(`loopTargetMissing.${action}.daily-release`).disabled
    ).toBe(true);
    expect(byTestId<HTMLButtonElement>(`loopTargetMissing.${action}.other`).disabled).toBe(false);
  });

  it("shows an invalid cron expression without blaming the room", async () => {
    dispose = mount({ alerts: [alert({ error: "Invalid cron expression: bad list" })] });
    await waitFor(() => expect(byTestId("loopTargetMissing.modal")).toBeTruthy());
    const text = byTestId("loopTargetMissing.modal").textContent ?? "";
    expect(text).toContain("Loops that cannot run");
    expect(text).toContain("Invalid cron expression: bad list");
    expect(text).not.toContain("does not exist");
  });
});
