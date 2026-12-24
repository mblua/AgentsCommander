import { For, Show } from "solid-js";
import type { AppSettings } from "../../../shared/types";
import { FEATURE_FLAG_GROUPS, featureFlagValue, type FeatureFlagKey } from "./featureFlags";
import "../../styles/feature-flags.css";

interface FeatureFlagsSectionProps {
  settings: AppSettings;
  disabled: boolean;
  onChange: (key: FeatureFlagKey, checked: boolean) => void;
}

export default function FeatureFlagsSection(props: FeatureFlagsSectionProps) {
  return (
    <For each={FEATURE_FLAG_GROUPS}>
      {(group, index) => {
        const development = index() === 1;
        const titleId = `settings-feature-flags-title-${index()}`;
        return (
          <>
            <Show when={development}>
              <hr class="settings-feature-flags-divider" />
            </Show>
            <div
              class="settings-section"
              classList={{
                "settings-feature-flags-dev": development,
                "settings-hint-warning": development,
              }}
              role="group"
              aria-labelledby={titleId}
            >
              <div class="settings-section-title" id={titleId}>{group.title}</div>
              <div>
                <For each={group.flags}>
                  {(flag) => {
                    const checked = () => featureFlagValue(props.settings, flag);
                    const testId = `settings.general.${flag.key}`;
                    const noteId = flag.note ? `settings-note-${flag.key}` : undefined;
                    return (
                      <>
                        <label data-ac-setting={flag.key} class="settings-checkbox-field">
                          <input
                            type="checkbox"
                            class="settings-checkbox"
                            checked={checked()}
                            disabled={props.disabled}
                            onChange={(e) => props.onChange(flag.key, e.currentTarget.checked)}
                            aria-describedby={noteId}
                            data-ac-testid={testId}
                            data-ac-role="checkbox"
                            data-ac-state={checked() ? "checked" : "unchecked"}
                          />
                          <span>{flag.label}</span>
                        </label>
                        <Show when={flag.note}>
                          <div
                            id={noteId}
                            class="settings-hint settings-feature-flags-note"
                            data-ac-testid={`${testId}.hint`}
                          >
                            {flag.note}
                          </div>
                        </Show>
                      </>
                    );
                  }}
                </For>
              </div>
            </div>
          </>
        );
      }}
    </For>
  );
}
