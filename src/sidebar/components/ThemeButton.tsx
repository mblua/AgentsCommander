import { Component, createEffect, createSignal } from "solid-js";
import { SettingsAPI, emitThemeChanged } from "../../shared/ipc";
import { settingsStore } from "../../shared/stores/settings";

interface ThemeButtonProps {
  class: string;
  onError: (message: string) => void;
}

const ThemeButton: Component<ThemeButtonProps> = (props) => {
  const [isLight, setLight] = createSignal(settingsStore.current?.themeLight ?? false);

  createEffect(() => {
    const light = settingsStore.current?.themeLight;
    if (light !== undefined) setLight(light);
  });

  const applyTheme = (light: boolean) => {
    setLight(light);
    document.documentElement.classList.toggle("light-theme", light);
    emitThemeChanged(light).catch(console.error);
  };

  const handleToggleTheme = async () => {
    const previousValue = isLight();
    const newValue = !previousValue;
    applyTheme(newValue);
    try {
      await SettingsAPI.setThemeLight(newValue);
      settingsStore.refresh();
    } catch (err) {
      applyTheme(previousValue);
      const msg = err instanceof Error ? err.message : String(err);
      props.onError(`Failed to switch to ${newValue ? "light" : "dark"} theme: ${msg}`);
    }
  };

  const themeState = () => {
    if (!settingsStore.current) return "disabled";
    return isLight() ? "light" : "dark";
  };

  return (
    <button
      type="button"
      class={props.class}
      disabled={!settingsStore.current}
      onClick={handleToggleTheme}
      title="Toggle theme"
      aria-label="Toggle theme"
      data-ac-testid="actionBar.theme"
      data-ac-role="button"
      data-ac-state={themeState()}
    >
      {isLight() ? "\uD83C\uDF19" : "\u2600\uFE0F"}
    </button>
  );
};

export default ThemeButton;
