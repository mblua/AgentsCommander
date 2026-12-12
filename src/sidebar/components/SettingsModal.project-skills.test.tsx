// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import SettingsModal from "./SettingsModal";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  click,
  input,
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  settingsSnapshot,
  waitFor,
} from "../../shared/testing/ui-harness";

function deferred() {
  let resolve!: () => void;
  const promise = new Promise<void>((done) => { resolve = done; });
  return { promise, resolve };
}

describe("SettingsModal project skills", () => {
  let cleanupDom: () => void;
  let fake: FakeTransport;

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
    fake = new FakeTransport();
    fake.resolve("get_web_server_status", false);
    fake.resolve("get_coding_agent_catalog", []);
    fake.resolve("list_reseedable_agent_commands", []);
  });

  afterEach(() => {
    cleanupDom();
    resetUiStoresForTests();
    document.body.replaceChildren();
  });

  function mount() {
    const onClose = vi.fn();
    const rendered = renderWithFakeTransport(
      () => <SettingsModal section="general" onClose={onClose} />,
      fake,
    );
    const field = (key: string) =>
      rendered.root.querySelector<HTMLInputElement>(`[data-ac-testid="settings.general.${key}"]`)!;
    const expectDisabled = (busy: boolean) => {
      expect(field("projectSkillSeedingQuestionBoard").disabled).toBe(busy);
      expect(field("projectSkillSeedingSelfHandoff").disabled).toBe(busy);
    };
    return { ...rendered, onClose, field, expectDisabled };
  }

  it("skill_checkboxes_are_disabled_while_the_api_server_saves", async () => {
    const snapshot = settingsSnapshot({ apiServerEnabled: false });
    const save = deferred();
    const start = deferred();
    let running = false;
    fake.resolve("get_settings", snapshot);
    fake.onInvoke("api_server_status", () => running);
    fake.resolve("save_settings_draft", save.promise);
    fake.onInvoke("start_api_server", async () => {
      await start.promise;
      running = true;
      return true;
    });

    const r = mount();
    try {
      await waitFor(() => {
        expect(r.field("apiServerEnabled").checked).toBe(false);
        r.expectDisabled(false);
      });
      const port =
        r.root.querySelector<HTMLInputElement>('[data-ac-setting="apiServerPort"] input')!;
      input(port, String(snapshot.apiServerPort + 1));
      click(r.field("apiServerEnabled"));
      await waitFor(() => expect(fake.callsFor("save_settings_draft")).toHaveLength(1));
      expect(fake.callsFor("start_api_server")).toHaveLength(0);
      r.expectDisabled(true);

      save.resolve();
      await waitFor(() => expect(fake.callsFor("start_api_server")).toHaveLength(1));
      r.expectDisabled(true);

      start.resolve();
      await waitFor(() => {
        r.expectDisabled(false);
        expect(r.field("apiServerEnabled").checked).toBe(true);
      });
    } finally {
      r.cleanup();
    }
  });

  it("save_succeeds_when_the_post_save_refresh_fails", async () => {
    const snapshot = settingsSnapshot({
      projectSkillSeeding: { questionBoard: true, selfHandoff: true },
    });
    fake.resolve("api_server_status", false);
    fake.onInvoke("get_settings", () => {
      if (fake.callsFor("save_settings_draft").length) throw new Error("refresh failed");
      return snapshot;
    });
    fake.resolve("save_settings_draft", undefined);

    const r = mount();
    try {
      const board = () => r.field("projectSkillSeedingQuestionBoard");
      await waitFor(() => expect(board().checked).toBe(true));
      click(board());
      expect(board().checked).toBe(false);
      click(r.root.querySelector('[data-ac-testid="settings.save"]')!);
      await waitFor(() => expect(r.onClose).toHaveBeenCalledTimes(1));
      const saves = fake.callsFor("save_settings_draft");
      expect(saves).toHaveLength(1);
      expect(saves[0].args).toHaveProperty("draft.projectSkillSeeding.saveChanges", {
        questionBoard: false,
      });
      expect(r.root.querySelector(".modal-save-error")).toBeNull();
    } finally {
      r.cleanup();
    }
  });
});
