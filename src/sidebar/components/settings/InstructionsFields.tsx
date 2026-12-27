// The instructions file name and its size limit in a Coding Agent card.
// Controlled: the modal owns every value; this block keeps no state.
import type { Component } from "solid-js";
import {
  defaultInstructionsFilename, defaultInstructionsMaxBytes,
} from "../../../shared/profile-utils";

export interface InstructionsFieldsProps {
  command: string;
  filename: string | undefined;
  maxBytes: number | undefined;
  onFilename: (value: string) => void;
  onMaxBytes: (value: number | undefined) => void;
  testid: string;
}

export const InstructionsFields: Component<InstructionsFieldsProps> = (props) => {
  const onMaxBytesInput = (input: HTMLInputElement) => {
    const digits = input.value.replace(/\D/g, "");
    // Written back here: an unchanged number would not refresh the visible text.
    input.value = digits;
    props.onMaxBytes(digits === "" ? undefined : Number(digits));
  };
  return (
    <>
      <label class="settings-field">
        <span class="settings-label">Instructions file</span>
        <input
          class="settings-input"
          value={props.filename ?? ""}
          onInput={(e) => props.onFilename(e.currentTarget.value)}
          placeholder={defaultInstructionsFilename(props.command)}
          data-ac-testid={`${props.testid}.instructionsFilename`}
          data-ac-role="textbox"
        />
      </label>
      <div class="settings-hint">
        Filename AC writes into the agent root at launch (its AC context +
        Role.md). Leave blank to use the default shown.
      </div>
      <label class="settings-field">
        <span class="settings-label">Maximum size (bytes)</span>
        <input
          class="settings-input"
          inputMode="numeric"
          value={props.maxBytes ?? ""}
          onInput={(e) => onMaxBytesInput(e.currentTarget)}
          placeholder={String(defaultInstructionsMaxBytes(props.command) ?? "No limit")}
          data-ac-testid={`${props.testid}.instructionsMaxBytes`}
          data-ac-role="textbox"
        />
      </label>
      <div class="settings-hint">
        You get a warning at launch when the generated file is larger than this.
        Leave blank to use the default shown.
      </div>
    </>
  );
};
