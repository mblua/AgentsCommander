// Light/dark choice of the mobile layout. It belongs to this browser only: it is never
// sent to the app settings or to other clients.
import { createSignal, type Accessor } from "solid-js";

const STORAGE_KEY = "agentscommander.mobile.theme";

export interface MobileThemeHandle {
  /** True for light, false for dark, null while the mobile layout follows the app theme. */
  choice: Accessor<boolean | null>;
  choose: (light: boolean) => void;
}

function readChoice(): boolean | null {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    return saved === "light" || saved === "dark" ? saved === "light" : null;
  } catch {
    return null;
  }
}

export function createMobileTheme(): MobileThemeHandle {
  const [choice, setChoice] = createSignal(readChoice());

  const choose = (light: boolean): void => {
    setChoice(light);
    try {
      localStorage.setItem(STORAGE_KEY, light ? "light" : "dark");
    } catch {
      // Storage is optional. The choice still applies until this page reloads.
    }
  };

  return { choice, choose };
}
