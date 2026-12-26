// Settings > General > Agents > AgentsCommander skills: one seeding switch per default skill.
// The modal owns the draft and Save; the backend seeds on project create/register and at app start.
import { For, type Component } from "solid-js";
import type { AppSettings } from "../../../shared/types";
import { projectSkillSeedingOf } from "../settings-save";

type ProjectSkillSeeding = NonNullable<AppSettings["projectSkillSeeding"]>;

const SKILLS: { key: keyof ProjectSkillSeeding; setting: string; label: string }[] = [
  {
    key: "questionBoard",
    setting: "projectSkillSeedingQuestionBoard",
    label: "Seed the question-board skill into projects",
  },
  {
    key: "selfHandoff",
    setting: "projectSkillSeedingSelfHandoff",
    label: "Seed the self-handoff skill into projects",
  },
];

export interface ProjectSkillSeedingSettingsProps {
  data: AppSettings;
  busy: boolean;
  set: (key: "projectSkillSeeding", value: ProjectSkillSeeding) => void;
}

const ProjectSkillSeedingSettings: Component<ProjectSkillSeedingSettingsProps> = (props) => {
  const current = () => projectSkillSeedingOf(props.data);
  return (
    <div class="settings-section">
      <div class="settings-section-title">AgentsCommander skills</div>
      <For each={SKILLS}>
        {(skill) => (
          <label data-ac-setting={skill.setting} class="settings-checkbox-field">
            <input
              type="checkbox"
              class="settings-checkbox"
              checked={current()[skill.key]}
              disabled={props.busy}
              onChange={(e) =>
                props.set("projectSkillSeeding", {
                  ...current(),
                  [skill.key]: e.currentTarget.checked,
                })
              }
              data-ac-testid={`settings.general.${skill.setting}`}
            />
            <span>{skill.label}</span>
          </label>
        )}
      </For>
      <div class="settings-hint" data-ac-testid="settings.general.projectSkillSeeding.hint">
        AgentsCommander adds these default skills to each project's .ac/project-skills folder when a
        project is created or registered and at app start, if they are missing. It never overwrites
        a skill you edited. Turning one off stops adding or repairing it in every project; copies
        already there are kept. On by default.
      </div>
    </div>
  );
};

export default ProjectSkillSeedingSettings;
