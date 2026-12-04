import { Component } from "solid-js";
import type { AppSettings } from "../../shared/types";
import { SettingsAPI } from "../../shared/ipc";
import { settingsStore } from "../../shared/stores/settings";
import { message } from "../../shared/language";
import CodingAgentQuickConfiguration from "./CodingAgentQuickConfiguration";
import LanguageSetting from "./settings/LanguageSetting";

// The first-run Welcome flow is now a thin wrapper over the reusable
// CodingAgentQuickConfiguration. Every `onboardingDismissed` write lives here:
// the reusable component never touches first-run state, so other consumers can
// mount it without dismissing onboarding as a side effect.
// Text is read in the JSX props, never stored, so a language change updates it.

const OnboardingModal: Component<{ onClose: () => void }> = (props) => {
  // Cancel path: persist dismissal, then close. Escape resolves to this same
  // callback, so keyboard and pointer dismissal stay identical.
  const dismissAndClose = async () => {
    try {
      const settings = await SettingsAPI.get();
      await SettingsAPI.update({ ...settings, onboardingDismissed: true });
      settingsStore.refresh();
    } catch {}
    props.onClose();
  };

  // Success path: dismissal rides along in the same single settings write that
  // persists the new agent, preserving the earlier atomic update.
  const withDismissal = (settings: AppSettings): AppSettings => ({
    ...settings,
    onboardingDismissed: true,
  });

  return (
    <CodingAgentQuickConfiguration
      title={message("welcome.title")}
      message={message("welcome.intro")}
      ariaLabel={message("welcome.dialogLabel")}
      languageSetting={
        <LanguageSetting
          welcome={{
            help: message("welcome.languageHelp"),
            error: message("welcome.languageError"),
          }}
        />
      }
      showInstallStatus={true}
      onCancel={() => void dismissAndClose()}
      onBeforeSave={withDismissal}
      onClose={props.onClose}
    />
  );
};

export default OnboardingModal;
