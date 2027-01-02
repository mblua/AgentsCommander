// Shared setup for the restart-failure toast tests (wake, discovery
// menu, session row). Each test renders its component next to ToastHost, makes
// `restart_session` reject with the backend's unresolved-reference string (or
// resolve), triggers the restart, and asserts the toast or its absence.
import type { JSX } from "solid-js";
import { afterEach, beforeEach, expect } from "vitest";
import ToastHost from "../../shared/components/ToastHost";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  session,
  waitFor,
} from "../../shared/testing/ui-harness";

export const UNRESOLVED_REJECT =
  "unresolved_coding_agent_reference: 'claude-old' matches no configured coding agent";
export const UNRESOLVED_TEXT =
  "Can't restart this session: its coding agent 'claude-old' is no longer in Settings. Right-click the session, choose Coding Agent, pick one, then restart.";

function toastItem(): HTMLElement | null {
  return document.body.querySelector<HTMLElement>('[data-ac-testid="toast.item"]');
}

async function expectPlainErrorToast(): Promise<void> {
  await waitFor(() => expect(toastItem()).toBeTruthy());
  expect(toastItem()?.dataset.acKind).toBe("error");
  const text = toastItem()?.textContent ?? "";
  expect(text).toContain(UNRESOLVED_TEXT);
  expect(text).not.toContain("unresolved_coding_agent_reference");
}

async function expectNoToastAfterRestart(fake: FakeTransport): Promise<void> {
  await waitFor(() => expect(fake.callsFor("restart_session")).toHaveLength(1));
  // Let the resolved restart settle so a late toast would already be rendered.
  await new Promise((r) => setTimeout(r, 0));
  expect(toastItem()).toBeNull();
}

export interface RestartToastCase {
  setup: (fake: FakeTransport) => void;
  ui: () => JSX.Element;
  trigger: (root: HTMLElement) => Promise<void>;
}

/** Registers the DOM stub and store reset hooks shared by restart-toast suites. */
export function setupRestartToastHooks(): void {
  let cleanupDom: (() => void) | null = null;

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
  });

  afterEach(() => {
    cleanupDom?.();
    cleanupDom = null;
    resetUiStoresForTests();
    document.body.replaceChildren();
  });
}

/** Runs one restart-toast leg (failure toast or silent success) and returns the
 *  number of `restart_session` IPC calls made. */
export async function runRestartToastCase(
  c: RestartToastCase,
  outcome: "reject" | "resolve",
): Promise<number> {
  const fake = new FakeTransport();
  c.setup(fake);
  if (outcome === "reject") fake.reject("restart_session", UNRESOLVED_REJECT);
  else fake.resolve("restart_session", session());
  const rendered = renderWithFakeTransport(
    () => (
      <>
        {c.ui()}
        <ToastHost />
      </>
    ),
    fake,
  );
  try {
    await c.trigger(rendered.root);
    if (outcome === "reject") await expectPlainErrorToast();
    else await expectNoToastAfterRestart(fake);
    return fake.callsFor("restart_session").length;
  } finally {
    rendered.cleanup();
  }
}
