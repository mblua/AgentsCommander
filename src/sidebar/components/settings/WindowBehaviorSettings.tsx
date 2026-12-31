// Settings > General > Appearance > Window: the window behavior checkboxes.
// Presentational only; the modal owns the draft and Save/Cancel.
import type { Component } from "solid-js";
import type { AppSettings } from "../../../shared/types";

export interface WindowBehaviorSettingsProps {
  data: AppSettings;
  set: (
    key: "sidebarAlwaysOnTop" | "raiseTerminalOnClick" | "autoHideGroupRail",
    value: boolean,
  ) => void;
}

const WindowBehaviorSettings: Component<WindowBehaviorSettingsProps> = (props) => (
  <>
    <label data-ac-setting="sidebarAlwaysOnTop" class="settings-checkbox-field">
      <input
        type="checkbox"
        class="settings-checkbox"
        checked={props.data.sidebarAlwaysOnTop}
        onChange={(e) => props.set("sidebarAlwaysOnTop", e.currentTarget.checked)}
      />
      <span>Sidebar always on top</span>
    </label>
    <label data-ac-setting="raiseTerminalOnClick" class="settings-checkbox-field">
      <input
        type="checkbox"
        class="settings-checkbox"
        checked={props.data.raiseTerminalOnClick}
        onChange={(e) => props.set("raiseTerminalOnClick", e.currentTarget.checked)}
      />
      <span>Raise terminal when clicking sidebar</span>
    </label>
    <label data-ac-setting="autoHideGroupRail" class="settings-checkbox-field">
      <input
        type="checkbox"
        class="settings-checkbox"
        checked={props.data.autoHideGroupRail ?? true}
        onChange={(e) => props.set("autoHideGroupRail", e.currentTarget.checked)}
        data-ac-testid="settings.general.autoHideGroupRail"
      />
      <span>Auto-hide group rail</span>
    </label>
    <div class="settings-hint" data-ac-testid="settings.general.autoHideGroupRail.hint">
      Move the pointer to the window edge to show it over the sidebar. When off, the rail is
      always visible.
    </div>
  </>
);

export default WindowBehaviorSettings;
