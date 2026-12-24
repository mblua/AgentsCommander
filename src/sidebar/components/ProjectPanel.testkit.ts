import { afterEach, beforeEach } from "vitest";
import { installBrowserDomStubs, resetUiStoresForTests } from "../../shared/testing/ui-harness";

/** Registers the DOM and store reset hooks the ProjectPanel badge suites share. */
export function installProjectPanelHooks(): void {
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
