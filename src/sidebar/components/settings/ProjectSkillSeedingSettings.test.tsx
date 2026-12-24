// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import { baseSettings } from "../../../shared/testing/base-settings";
import ProjectSkillSeedingSettings from "./ProjectSkillSeedingSettings";

describe("ProjectSkillSeedingSettings", () => {
  let dispose: () => void;

  function mount(data = baseSettings(), busy = false) {
    const host = document.createElement("div");
    document.body.appendChild(host);
    const set = vi.fn();
    const unmount = render(
      () => <ProjectSkillSeedingSettings data={data} busy={busy} set={set} />,
      host,
    );
    dispose = () => {
      unmount();
      host.remove();
    };
    const checkbox = (name: string) =>
      host.querySelector<HTMLInputElement>(
        `[data-ac-testid="settings.general.projectSkillSeeding${name}"]`,
      )!;
    const questionBoard = checkbox("QuestionBoard");
    const selfHandoff = checkbox("SelfHandoff");
    return { host, set, questionBoard, selfHandoff };
  }

  afterEach(() => dispose());

  it("defaults_checked_when_field_missing", () => {
    const { host, questionBoard, selfHandoff } = mount();
    const title = host.querySelector(".settings-section-title");
    expect(title?.textContent).toBe("AgentsCommander skills");
    expect(questionBoard.checked).toBe(true);
    expect(selfHandoff.checked).toBe(true);
  });

  it("unchecking_emits_full_object", () => {
    const { set, questionBoard } = mount();
    questionBoard.click();
    expect(set).toHaveBeenCalledTimes(1);
    expect(set).toHaveBeenCalledWith("projectSkillSeeding", {
      questionBoard: false,
      selfHandoff: true,
    });
  });

  it("reflects_saved_value", () => {
    const data = baseSettings({ projectSkillSeeding: { questionBoard: true, selfHandoff: false } });
    const { questionBoard, selfHandoff } = mount(data);
    expect(questionBoard.checked).toBe(true);
    expect(selfHandoff.checked).toBe(false);
  });

  it("disabled_while_saving", () => {
    const { questionBoard, selfHandoff } = mount(baseSettings(), true);
    expect(questionBoard.disabled).toBe(true);
    expect(selfHandoff.disabled).toBe(true);
  });
});
