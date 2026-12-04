import type {
  AppSettings,
  AppSettingsWire,
  AgentConfig,
  AgentConfigWire,
  ProfileCellConfig,
  ProfileCellConfigWire,
  CodingAgentProfilesConfigWire,
  AgentConfigWireInput,
  CodingAgentDefinitionWireInput,
  ProfileCellConfigWireInput,
  CodingAgentProfilesWireInput,
  SettingsSnapshotWireInput,
  CatalogReportWireInput,
  CodingAgentDefinitionProjection,
  ProfileCellConfigProjection,
  CodingAgentProfilesProjection,
  SettingsSnapshotProjection,
  CatalogReportProjection,
  CodingAgentProfilesConfig,
} from "../types";

// Frozen selection set W; do not substitute runtime whitespace rules.
export function hasConfigurationContent(value: string): boolean {
  return /[^\u0009-\u000D\u0020\u00A0\u1680\u2000-\u200A\u2028\u2029\u202F\u205F\u3000\uFEFF]/u.test(
    value,
  );
}

export function selectConfigurationText(
  input: { command?: unknown; baseCommand?: unknown; additionalArguments?: unknown },
  key: "baseCommand" | "additionalArguments",
): string | undefined {
  const hasNew = Object.hasOwn(input, key);
  const hasOld = Object.hasOwn(input, "command");
  const current = input[key];
  const legacy = input.command;
  if ((hasNew && typeof current !== "string") || (hasOld && typeof legacy !== "string")) {
    throw new Error("Invalid configuration: command fields must be strings when present.");
  }
  if (typeof current === "string" && hasConfigurationContent(current)) return current;
  if (typeof legacy === "string" && hasConfigurationContent(legacy)) return legacy;
  if (typeof current === "string") return current;
  if (typeof legacy === "string") return legacy;
  return undefined;
}

export function decodeBaseCommand<T extends AgentConfigWireInput | CodingAgentDefinitionWireInput>(
  input: T,
): Omit<T, "baseCommand" | "command"> & { command?: string } {
  const command = selectConfigurationText(input, "baseCommand");
  if (!Object.hasOwn(input, "baseCommand")) {
    return input as Omit<T, "baseCommand" | "command"> & { command?: string };
  }
  const { baseCommand: _baseCommand, command: _command, ...rest } = input;
  return command === undefined ? rest : { ...rest, command };
}

export function decodeProfileCell(input: ProfileCellConfigWireInput): ProfileCellConfigProjection {
  const command = selectConfigurationText(input, "additionalArguments");
  if (!Object.hasOwn(input, "additionalArguments")) {
    return input as ProfileCellConfigProjection;
  }
  const { additionalArguments: _additionalArguments, command: _command, ...rest } = input;
  return command === undefined ? rest : { ...rest, command };
}

export function decodeProfiles(input: CodingAgentProfilesWireInput): CodingAgentProfilesProjection {
  let changed = false;
  const profilesByAgent =
    input.profilesByAgent &&
    Object.fromEntries(
      Object.entries(input.profilesByAgent).map(([agent, cells]) => {
        let cellsChanged = false;
        const projected = Object.fromEntries(
          Object.entries(cells).map(([slot, cell]) => {
            const decoded = decodeProfileCell(cell);
            if (decoded !== cell) cellsChanged = true;
            return [slot, decoded];
          }),
        );
        if (cellsChanged) changed = true;
        return [
          agent,
          cellsChanged ? projected : (cells as Record<string, ProfileCellConfigProjection>),
        ];
      }),
    );
  return changed ? { ...input, profilesByAgent } : (input as CodingAgentProfilesProjection);
}

export function decodeSettings(input: SettingsSnapshotWireInput): SettingsSnapshotProjection {
  const agents = input.agents?.map(decodeBaseCommand);
  const agentsChanged = agents?.some((agent, index) => agent !== input.agents![index]);
  const codingAgentProfiles =
    input.codingAgentProfiles && decodeProfiles(input.codingAgentProfiles);
  if (!agentsChanged && codingAgentProfiles === input.codingAgentProfiles) {
    return input as SettingsSnapshotProjection;
  }
  return {
    ...input,
    ...(agentsChanged ? { agents } : {}),
    ...(codingAgentProfiles !== input.codingAgentProfiles ? { codingAgentProfiles } : {}),
  } as SettingsSnapshotProjection;
}

export function decodeCatalog(
  input: CodingAgentDefinitionWireInput[],
): CodingAgentDefinitionProjection[] {
  const catalog = input.map(decodeBaseCommand);
  return catalog.some((row, index) => row !== input[index])
    ? catalog
    : (input as CodingAgentDefinitionProjection[]);
}

export function decodeCatalogReport(input: CatalogReportWireInput): CatalogReportProjection {
  const catalog = input.catalog && decodeCatalog(input.catalog);
  return catalog === input.catalog ? (input as CatalogReportProjection) : { ...input, catalog };
}

// Outbound configuration writes emit only the canonical keys; internal command
// members carry effective text and never forward legacy copies.
export function encodeAgent({ command, ...rest }: AgentConfig): AgentConfigWire {
  return { ...rest, baseCommand: command };
}

export function encodeProfileCell({ command, ...rest }: ProfileCellConfig): ProfileCellConfigWire {
  return { ...rest, additionalArguments: command };
}

export function encodeProfiles(profiles: CodingAgentProfilesConfig): CodingAgentProfilesConfigWire {
  return {
    ...profiles,
    profilesByAgent: Object.fromEntries(
      Object.entries(profiles.profilesByAgent).map(([agent, cells]) => [
        agent,
        Object.fromEntries(
          Object.entries(cells).map(([slot, cell]) => [slot, encodeProfileCell(cell)]),
        ),
      ]),
    ),
  };
}

export function encodeSettings(settings: AppSettings): AppSettingsWire {
  return {
    ...settings,
    agents: settings.agents.map(encodeAgent),
    codingAgentProfiles: encodeProfiles(settings.codingAgentProfiles),
  };
}
