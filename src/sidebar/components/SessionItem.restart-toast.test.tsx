// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import SessionItem from "./SessionItem";
import {
  baseSettings,
  click,
  contextMenu,
  session,
  waitFor
} from "../../shared/testing/ui-harness";
import {
  type RestartToastCase,
  runRestartToastCase,
  setupRestartToastHooks,
} from "./restart-toast-harness";

const sessionId = "sess-1";
const restartSelector = `[data-ac-testid="session.${sessionId}.restart"]`;

const sessionRestartCase: RestartToastCase = {
  setup: (fake) => fake.resolve("get_settings", baseSettings()),
  ui: () => <SessionItem session={session({ id: sessionId })} isActive={false} />,
  trigger: async (root) => {
    contextMenu(root.firstElementChild!);
    await waitFor(() => expect(document.body.querySelector(restartSelector)).toBeTruthy());
    click(document.body.querySelector(restartSelector)!);
  },
};

describe("SessionItem Restart Session toast", () => {
  setupRestartToastHooks();

  it("restarting_a_session_row_shows_the_plain_error_toast", async () => {
    expect(await runRestartToastCase(sessionRestartCase, "reject")).toBe(1);
  });

  it("a_successful_session_row_restart_shows_no_toast", async () => {
    expect(await runRestartToastCase(sessionRestartCase, "resolve")).toBe(1);
  });
});
