import { createSignal, createUniqueId, For, Show, type Component } from "solid-js";
import { LANGUAGES, language, setLanguage } from "../../../shared/language";

const SETTINGS_HELP =
  "Applies immediately to this app or browser only. Save and Cancel do not change it. " +
  "During Preview, only the terminal status bar and the Welcome dialog are translated.";
const SETTINGS_ERROR = "Could not save the language. The previous language is still active.";

/** Without `welcome`, this is the Settings field, whose text stays in English. */
const LanguageSetting: Component<{ welcome?: { help: string; error: string } }> = (props) => {
  const [saveFailed, setSaveFailed] = createSignal(false);
  const id = createUniqueId();
  const testId = () => (props.welcome ? "onboarding.language" : "settings.general.language");

  const choose = (select: HTMLSelectElement) => {
    const choice = LANGUAGES.find((entry) => entry.code === select.value);
    setSaveFailed(!choice || !setLanguage(choice.code));
    // The signal does not change after a failed save, so Solid does not reset the control.
    select.value = language();
  };

  return (
    <div data-ac-setting={props.welcome ? undefined : "language"} class="settings-field">
      <label class="settings-label" for={`${id}-select`} lang="en">Language (Preview)</label>
      <select
        id={`${id}-select`}
        class="settings-input"
        aria-describedby={saveFailed() ? `${id}-help ${id}-error` : `${id}-help`}
        onChange={(event) => choose(event.currentTarget)}
        data-ac-testid={testId()}
        data-ac-state={language()}
      >
        <For each={LANGUAGES}>
          {(entry) => (
            <option value={entry.code} lang={entry.code} selected={entry.code === language()}>
              {entry.name}
            </option>
          )}
        </For>
      </select>
      <div id={`${id}-help`} class="settings-hint">{props.welcome?.help ?? SETTINGS_HELP}</div>
      <Show when={saveFailed()}>
        <div
          id={`${id}-error`}
          class="settings-hint settings-hint-error"
          role="alert"
          data-ac-testid={`${testId()}.error`}
        >
          {props.welcome?.error ?? SETTINGS_ERROR}
        </div>
      </Show>
    </div>
  );
};

export default LanguageSetting;
