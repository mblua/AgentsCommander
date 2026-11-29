// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { FakeTransport } from "./testing/fake-transport";
import { baseSettings, settingsSnapshot } from "./testing/ui-harness";
import type {
  SettingsSnapshot, SettingsSnapshotProjection, CatalogReport, CatalogReportProjection,
  CodingAgentDefinition, CodingAgentDefinitionProjection, ProfileCellConfig,
} from "./types";

describe("selection-lock transport contract", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    vi.resetModules();
  });

  function legacyTarget(overrides: Record<string, unknown> = {}): Record<string, unknown> {
    return {
      workgroupName: "wg-12-ac-dev-team-v4",
      workgroupPath: "C:\\proj\\.ac\\wg-12",
      replicaName: "dev-webpage-ui-v4",
      replicaPath: "C:\\proj\\.ac\\wg-12\\__agent_dev-webpage-ui-v4",
      identityPath: "C:\\proj\\.ac\\wg-12\\__agent_dev-webpage-ui-v4\\identity.json",
      originProject: "proj",
      liveSessionIds: ["sess-1"],
      ...overrides,
    };
  }

  it("sends both removal operations and both default operations as exact wire names inside {request}", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    fake.resolve("preview_selection_lock_removal", {
      scope: "replica",
      targetFingerprint: "fp-removal-preview",
      candidateCount: 1,
      countsComplete: true,
      protectedCount: 1,
      alreadyUnlockedCount: 0,
      invalidCount: 0,
      targets: [],
      warnings: [],
    });
    fake.resolve("apply_selection_lock_removal", {
      scope: "replica",
      targetFingerprint: "fp-removal-preview",
      removedCount: 1,
      removedReplicaPaths: ["C:\\replica"],
      alreadyUnlockedPaths: [],
      failedReplicaPaths: [],
      remainingProtectedCount: 0,
      candidateCount: 1,
      countsComplete: true,
      invalidCount: 0,
      errors: [],
      warnings: [],
    });
    fake.resolve("get_replica_selection_default", {
      targetReplicaPath: "C:\\replica",
      matrixPath: "C:\\matrix",
      default: null,
      defaultFingerprint: "fp-default",
      warnings: [],
    });
    fake.resolve("set_replica_selection_default", {
      targetReplicaPath: "C:\\replica",
      matrixPath: "C:\\matrix",
      default: {
        codingAgentId: "codex",
        requestedProfile: "fast",
        selectionLocked: true,
      },
      defaultFingerprint: "fp-default-set",
      warnings: [],
    });
    const restore = ipc.__setTransportForTests(fake);
    try {
      const previewRemoval = {
        targetReplicaPath: "C:\\replica",
        scope: "replica",
      } as const;
      const applyRemoval = {
        targetReplicaPath: "C:\\replica",
        scope: "kind",
        confirmedTargetFingerprint: "fp-removal-preview",
      } as const;
      const getDefault = { targetReplicaPath: "C:\\replica" } as const;
      const setDefault = {
        targetReplicaPath: "C:\\replica",
        codingAgentId: "codex",
        requestedProfile: "fast",
        selectionLocked: true,
        confirmedDefaultFingerprint: "fp-default-cas",
      } as const;

      await ipc.SettingsAPI.previewSelectionLockRemoval(previewRemoval);
      await ipc.SettingsAPI.applySelectionLockRemoval(applyRemoval);
      await ipc.SettingsAPI.getReplicaSelectionDefault(getDefault);
      const setResult = await ipc.SettingsAPI.setReplicaSelectionDefault(setDefault);

      expect(fake.callsFor("preview_selection_lock_removal")).toEqual([
        { cmd: "preview_selection_lock_removal", args: { request: previewRemoval } },
      ]);
      expect(fake.callsFor("apply_selection_lock_removal")).toEqual([
        { cmd: "apply_selection_lock_removal", args: { request: applyRemoval } },
      ]);
      expect(fake.callsFor("get_replica_selection_default")).toEqual([
        { cmd: "get_replica_selection_default", args: { request: getDefault } },
      ]);
      expect(fake.callsFor("set_replica_selection_default")).toEqual([
        { cmd: "set_replica_selection_default", args: { request: setDefault } },
      ]);
      // The confirmed default fingerprint crosses verbatim; the backend owns the CAS.
      expect(fake.lastCall("set_replica_selection_default")?.args).toEqual({
        request: { ...setDefault },
      });
      expect(setResult.default).toEqual({
        codingAgentId: "codex",
        requestedProfile: "fast",
        selectionLocked: true,
      });
      expect(setResult.defaultFingerprint).toBe("fp-default-set");
    } finally {
      restore();
    }
  });

  it("keeps the legacy ordinary assignment payload unchanged and never manufactures new fields", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const bareTarget = legacyTarget();
    fake.resolve("preview_coding_agent_profile_selection", {
      scope: "replica",
      targetCount: 1,
      liveSessionCount: 1,
      targetFingerprint: "fp-legacy",
      requiresExplicitConfirmation: false,
      targets: [bareTarget],
      warnings: [],
    });
    fake.resolve("apply_coding_agent_profile_selection", {
      scope: "replica",
      updatedCount: 1,
      restartedCount: 0,
      updatedReplicaPaths: ["C:\\replica"],
      restartedSessionIds: [],
      destroyedButNotRecreatedSessionIds: [],
      targetFingerprint: "fp-legacy",
      warnings: [],
      errors: [],
    });
    const restore = ipc.__setTransportForTests(fake);
    try {
      const previewRequest = {
        targetReplicaPath: "C:\\replica",
        codingAgentId: "codex",
        profile: "fast",
        scope: "replica",
        restartSessions: false,
      } as const;
      const applyRequest = {
        targetReplicaPath: "C:\\replica",
        codingAgentId: "codex",
        profile: "fast",
        scope: "replica",
        restartSessions: true,
        confirmedTargetFingerprint: "fp-legacy",
        typedConfirmation: "dev-webpage-ui-v4",
      } as const;

      const preview =
        await ipc.SettingsAPI.previewCodingAgentProfileSelection(previewRequest);
      await ipc.SettingsAPI.applyCodingAgentProfileSelection(applyRequest);

      const previewArgs = fake.lastCall("preview_coding_agent_profile_selection")?.args;
      const applyArgs = fake.lastCall("apply_coding_agent_profile_selection")?.args;
      expect(previewArgs).toEqual({ request: previewRequest });
      expect(applyArgs).toEqual({ request: applyRequest });
      expect(Object.keys(previewArgs?.request as Record<string, unknown>)).toEqual([
        "targetReplicaPath",
        "codingAgentId",
        "profile",
        "scope",
        "restartSessions",
      ]);
      expect(Object.keys(applyArgs?.request as Record<string, unknown>)).toEqual([
        "targetReplicaPath",
        "codingAgentId",
        "profile",
        "scope",
        "restartSessions",
        "confirmedTargetFingerprint",
        "typedConfirmation",
      ]);

      // An older backend's target has no new fields; they stay absent, never
      // normalized to "unlocked" or a synthesized pair.
      expect(preview.targets[0]).toEqual(bareTarget);
      expect("savedPair" in preview.targets[0]).toBe(false);
      expect("selectionState" in preview.targets[0]).toBe(false);
      expect("selectionError" in preview.targets[0]).toBe(false);
    } finally {
      restore();
    }
  });

  it("forwards the reviewed decision and its fingerprint without recomputation", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const decisions = {
      unlockedOnly: {
        fingerprint: "fp-decision-unlocked",
        eligiblePaths: ["C:\\a"],
        eligibleCount: 1,
        skippedLockedCount: 1,
        liveSessionCount: 1,
      },
      forceReviewed: {
        fingerprint: "fp-decision-force",
        eligiblePaths: ["C:\\a", "C:\\b"],
        eligibleCount: 2,
        skippedLockedCount: 0,
        liveSessionCount: 1,
      },
    };
    fake.resolve("preview_coding_agent_profile_selection", {
      scope: "kind",
      targetCount: 2,
      liveSessionCount: 1,
      targetFingerprint: "fp-top",
      requiresExplicitConfirmation: true,
      targets: [],
      warnings: [],
      countsComplete: true,
      candidateCount: 2,
      protectedCount: 1,
      invalidCount: 0,
      conflictCount: 1,
      decisions,
    });
    fake.resolve("apply_coding_agent_profile_selection", {
      scope: "kind",
      updatedCount: 2,
      restartedCount: 1,
      updatedReplicaPaths: ["C:\\a", "C:\\b"],
      restartedSessionIds: ["sess-1"],
      destroyedButNotRecreatedSessionIds: [],
      targetFingerprint: "fp-top",
      warnings: [],
      errors: [],
      newlyProtectedPaths: ["C:\\a", "C:\\b"],
      skippedLockedPaths: [],
      invalidPaths: [],
      lockedAfterApplyCount: 2,
      forceApplied: true,
    });
    const restore = ipc.__setTransportForTests(fake);
    try {
      const preview = await ipc.SettingsAPI.previewCodingAgentProfileSelection({
        targetReplicaPath: "C:\\replica",
        codingAgentId: "codex",
        profile: "fast",
        scope: "kind",
        restartSessions: false,
        assignmentMode: "assignAndLock",
      });
      expect(preview.decisions?.unlockedOnly.fingerprint).toBe("fp-decision-unlocked");
      expect(preview.decisions?.forceReviewed.fingerprint).toBe("fp-decision-force");

      const applyRequest = {
        targetReplicaPath: "C:\\replica",
        codingAgentId: "codex",
        profile: "fast",
        scope: "kind",
        restartSessions: true,
        confirmedTargetFingerprint: "fp-decision-force",
        assignmentMode: "assignAndLock",
        conflictDecision: "forceReviewed",
      } as const;
      const applied =
        await ipc.SettingsAPI.applyCodingAgentProfileSelection(applyRequest);
      expect(fake.lastCall("apply_coding_agent_profile_selection")?.args).toEqual({
        request: applyRequest,
      });
      const forwarded = fake.lastCall("apply_coding_agent_profile_selection")?.args
        .request as Record<string, unknown>;
      expect(forwarded.confirmedTargetFingerprint).toBe("fp-decision-force");
      expect(forwarded.conflictDecision).toBe("forceReviewed");
      expect(applied.forceApplied).toBe(true);
    } finally {
      restore();
    }
  });

  it("propagates errors and preserves null/unknown diagnostics without synthesizing state", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const restore = ipc.__setTransportForTests(fake);
    try {
      fake.reject("apply_selection_lock_removal", "stalePreview");
      await expect(
        ipc.SettingsAPI.applySelectionLockRemoval({
          targetReplicaPath: "C:\\replica",
          scope: "workgroup",
          confirmedTargetFingerprint: "fp",
        }),
      ).rejects.toBe("stalePreview");

      fake.reject("get_replica_selection_default", "configLockTimeout");
      await expect(
        ipc.SettingsAPI.getReplicaSelectionDefault({
          targetReplicaPath: "C:\\replica",
        }),
      ).rejects.toBe("configLockTimeout");

      const bare = legacyTarget();
      const unknownState = legacyTarget({
        selectionState: "unsupported-by-this-build",
        selectionError: "identity unreadable",
      });
      const locked = legacyTarget({
        savedPair: { codingAgentId: "codex", requestedProfile: "fast" },
        selectionState: "locked",
        selectionError: null,
      });
      fake.resolve("preview_selection_lock_removal", {
        scope: "kind",
        targetFingerprint: "fp-removal",
        candidateCount: 3,
        countsComplete: false,
        protectedCount: 1,
        alreadyUnlockedCount: 1,
        invalidCount: 1,
        targets: [bare, unknownState, locked],
        warnings: ["directory walk incomplete"],
      });
      const preview = await ipc.SettingsAPI.previewSelectionLockRemoval({
        targetReplicaPath: "C:\\replica",
        scope: "kind",
      });
      expect(preview.countsComplete).toBe(false);
      expect(preview.targets[0]).toEqual(bare);
      expect("selectionState" in preview.targets[0]).toBe(false);
      expect(preview.targets[1]).toMatchObject({
        selectionState: "unsupported-by-this-build",
        selectionError: "identity unreadable",
      });
      expect(preview.targets[1]?.selectionState).not.toBe("unlocked");
      expect(preview.targets[2]).toEqual(locked);
      expect(preview.warnings).toEqual(["directory walk incomplete"]);

      fake.resolve("apply_selection_lock_removal", {
        scope: "kind",
        targetFingerprint: "fp-removal",
        removedCount: 1,
        removedReplicaPaths: ["C:\\replica"],
        alreadyUnlockedPaths: ["C:\\other"],
        failedReplicaPaths: [],
        remainingProtectedCount: null,
        candidateCount: 3,
        countsComplete: false,
        invalidCount: 1,
        errors: [
          {
            code: "invalidSelectionState",
            message: "identity unreadable",
            sessionIds: [],
            replicaPaths: ["C:\\broken"],
          },
        ],
        warnings: [],
      });
      const applied = await ipc.SettingsAPI.applySelectionLockRemoval({
        targetReplicaPath: "C:\\replica",
        scope: "kind",
        confirmedTargetFingerprint: "fp-removal",
      });
      // Unknown candidates keep `null`; never a fabricated zero.
      expect(applied.remainingProtectedCount).toBeNull();
      expect(applied.errors[0]).toEqual({
        code: "invalidSelectionState",
        message: "identity unreadable",
        sessionIds: [],
        replicaPaths: ["C:\\broken"],
      });

      fake.resolve("get_replica_selection_default", {
        targetReplicaPath: "C:\\replica",
        matrixPath: "C:\\matrix",
        default: null,
        defaultFingerprint: "fp-default",
        warnings: ["malformed default is not reported absent"],
      });
      const fetched = await ipc.SettingsAPI.getReplicaSelectionDefault({
        targetReplicaPath: "C:\\replica",
      });
      expect(fetched.default).toBeNull();
      expect(fetched.defaultFingerprint).toBe("fp-default");
      expect(fetched.warnings).toEqual(["malformed default is not reported absent"]);
    } finally {
      restore();
    }
  });
});

describe("loop ipc payload contract", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.resetModules();
  });

  it("pins create and update request payloads in both directions", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    fake.resolve("create_loop", undefined);
    fake.resolve("update_loop", undefined);
    const restore = ipc.__setTransportForTests(fake);
    try {
      await ipc.LoopAPI.create("C:\\Project", {
        id: "nightly-audit",
        name: "Nightly audit",
        expr: "0 3 * * *",
        workgroup: "wg-17-dev-team",
        promptBody: "Audit the repository",
        busyCoordinator: "forceInject",
        sessionStart: "accumulate",
        enabled: false,
      });
      await ipc.LoopAPI.create("C:\\Project", {
        name: "Daily standup",
        expr: "0 9 * * 1-5",
        workgroup: "wg-17-dev-team",
        promptBody: "Post the standup digest",
      });
      await ipc.LoopAPI.update("C:\\Project", "nightly-audit", {
        sessionStart: "fresh",
        enabled: true,
      });
      await ipc.LoopAPI.update("C:\\Project", "weekly-audit", {
        name: "Weekly audit renamed",
        expr: "0 4 * * 1",
        workgroup: "wg-18-dev-team",
        promptBody: "Audit the repository weekly",
        busyCoordinator: "forceInject",
        sessionStart: "accumulate",
        enabled: false,
      });
      await ipc.LoopAPI.update("C:\\Project", "legacy-standup", {});
    } finally {
      restore();
    }
    expect(fake.callsFor("create_loop")).toEqual([
      {
        cmd: "create_loop",
        args: {
          request: {
            projectPath: "C:\\Project",
            id: "nightly-audit",
            name: "Nightly audit",
            expr: "0 3 * * *",
            workgroup: "wg-17-dev-team",
            promptBody: "Audit the repository",
            busyCoordinator: "forceInject",
            sessionStart: "accumulate",
            enabled: false,
          },
        },
      },
      {
        cmd: "create_loop",
        args: {
          request: {
            projectPath: "C:\\Project",
            id: null,
            name: "Daily standup",
            expr: "0 9 * * 1-5",
            workgroup: "wg-17-dev-team",
            promptBody: "Post the standup digest",
            busyCoordinator: null,
            sessionStart: null,
            enabled: null,
          },
        },
      },
    ]);
    expect(fake.callsFor("update_loop")).toEqual([
      {
        cmd: "update_loop",
        args: {
          request: {
            projectPath: "C:\\Project",
            id: "nightly-audit",
            name: null,
            expr: null,
            workgroup: null,
            promptBody: null,
            busyCoordinator: null,
            sessionStart: "fresh",
            enabled: true,
          },
        },
      },
      {
        cmd: "update_loop",
        args: {
          request: {
            projectPath: "C:\\Project",
            id: "weekly-audit",
            name: "Weekly audit renamed",
            expr: "0 4 * * 1",
            workgroup: "wg-18-dev-team",
            promptBody: "Audit the repository weekly",
            busyCoordinator: "forceInject",
            sessionStart: "accumulate",
            enabled: false,
          },
        },
      },
      {
        cmd: "update_loop",
        args: {
          request: {
            projectPath: "C:\\Project",
            id: "legacy-standup",
            name: null,
            expr: null,
            workgroup: null,
            promptBody: null,
            busyCoordinator: null,
            sessionStart: null,
            enabled: null,
          },
        },
      },
    ]);
  });
});

describe("tolerant configuration readers", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.resetModules();
  });

  // Literal oracle shared with P02: never derive expectations with trim or W.
  const whitespace = [
    "\u0009", "\u000A", "\u000B", "\u000C", "\u000D", "\u0020", "\u00A0", "\u1680",
    "\u2000", "\u2001", "\u2002", "\u2003", "\u2004", "\u2005", "\u2006", "\u2007",
    "\u2008", "\u2009", "\u200A", "\u2028", "\u2029", "\u202F", "\u205F", "\u3000", "\uFEFF",
  ];
  const selections: [Record<string, unknown>, string][] = [
    [{ current: "new" }, "new"],
    [{ command: "old" }, "old"],
    [{ current: "new", command: "old" }, "new"],
    [{ current: "", command: "old" }, "old"],
    [{ current: " ", command: "old" }, "old"],
    [{ current: "new", command: " " }, "new"],
    [{ current: "", command: "" }, ""],
    [{ current: " ", command: "\t" }, " "],
    [{ current: "", command: "\t" }, ""],
    [{ command: "\t" }, "\t"],
    [{ current: "\u0085", command: "legacy" }, "\u0085"],
    [{ current: "\uFEFF", command: "legacy" }, "legacy"],
    [{ current: "legacy", command: "\u0085" }, "legacy"],
    [{ current: "\uFEFF", command: "\u0085" }, "\u0085"],
    [{ current: "legacy", command: "\uFEFF" }, "legacy"],
    ...whitespace.flatMap((w): [Record<string, unknown>, string][] => [
      [{ current: w, command: "legacy" }, "legacy"],
      [{ current: w, command: "\t" }, w],
    ]),
    [{ current: whitespace.join(""), command: "legacy" }, "legacy"],
    ...["\u0085", "\u180E", "\u200B", "\u{1F680}"].map((c): [Record<string, unknown>, string] => [
      { current: `\t${c}\uFEFF`, command: "legacy" }, `\t${c}\uFEFF`,
    ]),
    [{ current: `${whitespace.join("")}new${whitespace.join("")}`, command: "legacy" },
      `${whitespace.join("")}new${whitespace.join("")}`],
  ];

  function fields(pair: Record<string, unknown>, key: string) {
    const { current, ...rest } = pair;
    return Object.prototype.hasOwnProperty.call(pair, "current") ? { ...rest, [key]: current } : rest;
  }

  // Tauri resolves structured objects; WS resolves JSON-decoded response values.
  describe.each(["tauri", "websocket"] as const)("%s-style responses", (style) => {
    const response = <T,>(value: T): T => style === "websocket"
      ? JSON.parse(JSON.stringify(value)) as T : value;

    it.each(selections)("selects original text for %j", async (pair, expected) => {
      const ipc = await import("./ipc");
      const fake = new FakeTransport();
      const base = fields(pair, "baseCommand");
      const cell = { enabled: true, env: {}, notes: "note", ...fields(pair, "additionalArguments") };
      const unrelated = { command: "unrelated", baseCommand: "also unrelated" };
      const definition = { key: "agent", ...base, metadata: unrelated, updateCommands: ["update"] };
      const raw = {
        ...settingsSnapshot(),
        agents: [{ id: "agent", ...base, metadata: unrelated }],
        codingAgentProfiles: {
          ...baseSettings().codingAgentProfiles,
          profilesByAgent: { agent: { A: cell } },
          metadata: unrelated,
        },
        metadata: unrelated,
      };
      const report = { catalog: [definition], warnings: [], unavailable: null, metadata: unrelated };
      const before = JSON.stringify({ raw, definition, report });
      const returned = response({ raw, catalog: [definition], report });
      const returnedBefore = JSON.stringify(returned);
      fake.resolve("get_settings", returned.raw);
      fake.resolve("get_coding_agent_catalog", returned.catalog);
      fake.resolve("get_coding_agent_catalog_report", returned.report);
      const restore = ipc.__setTransportForTests(fake);
      try {
        const settings: SettingsSnapshotProjection = await ipc.SettingsAPI.get();
        const catalog: CodingAgentDefinitionProjection[] = await ipc.CodingAgentsAPI.getCatalog();
        const decodedReport: CatalogReportProjection = await ipc.CodingAgentsAPI.getCatalogReport();
        expect(settings.agents![0].command).toBe(expected);
        expect(settings.codingAgentProfiles!.profilesByAgent!.agent.A.command).toBe(expected);
        expect(catalog[0].command).toBe(expected);
        expect(decodedReport.catalog![0].command).toBe(expected);
        expect(Object.prototype.hasOwnProperty.call(settings.agents![0], "baseCommand")).toBe(false);
        expect(Object.prototype.hasOwnProperty.call(settings.codingAgentProfiles!.profilesByAgent!.agent.A, "additionalArguments")).toBe(false);
        expect(Object.prototype.hasOwnProperty.call(catalog[0], "baseCommand")).toBe(false);
        expect(Object.prototype.hasOwnProperty.call(decodedReport.catalog![0], "baseCommand")).toBe(false);
        expect(settings.projectPathResolution).toEqual(raw.projectPathResolution);
        expect(settings).toMatchObject({ metadata: unrelated });
        expect(settings.agents![0]).toMatchObject({ metadata: unrelated });
        expect(settings.codingAgentProfiles).toMatchObject({ metadata: unrelated });
        expect(catalog[0]).toMatchObject({ metadata: unrelated, updateCommands: ["update"] });
        expect(decodedReport).toMatchObject({ metadata: unrelated, warnings: [], unavailable: null });
        expect(JSON.stringify({ raw, definition, report })).toBe(before);
        expect(JSON.stringify(returned)).toBe(returnedBefore);
      } finally {
        restore();
      }
    });

    it.each(["canonical-only", "mixed"])("sends edited internal command without stale wire keys after %s read", async (shape) => {
      const ipc = await import("./ipc");
      const fake = new FakeTransport();
      const historical = shape === "mixed" ? { command: "historical" } : {};
      const metadata = { command: "nested command", baseCommand: "nested base", additionalArguments: "nested suffix" };
      const raw = {
        ...settingsSnapshot(),
        agents: [{ id: "a", label: "Agent", color: "blue", envs: [], isolatedHome: false, ...historical, baseCommand: "base --old", metadata }],
        codingAgentProfiles: {
          ...baseSettings().codingAgentProfiles,
          profilesByAgent: { a: { A: {
            enabled: true, env: {}, notes: "keep", ...historical, additionalArguments: "--old", metadata,
          } } },
        },
      };
      fake.resolve("get_settings", response(raw));
      fake.resolve("update_settings", undefined);
      fake.resolve("save_settings_draft", undefined);
      fake.resolve("update_coding_agent_profiles", undefined);
      const before = JSON.stringify(raw);
      const restore = ipc.__setTransportForTests(fake);
      try {
        const decoded = await ipc.SettingsAPI.get();
        expect(decoded.agents[0].command).toBe("base --old");
        expect(decoded.codingAgentProfiles.profilesByAgent.a.A.command).toBe("--old");
        const profiles = {
          ...decoded.codingAgentProfiles,
          profilesByAgent: { a: { A: { ...decoded.codingAgentProfiles.profilesByAgent.a.A, command: "--edited" } } },
        };
        const edited = { ...decoded, agents: [{ ...decoded.agents[0], command: "base --edited" }], codingAgentProfiles: profiles };
        await ipc.SettingsAPI.update(edited);
        await ipc.SettingsAPI.saveDraft(edited);
        await ipc.SettingsAPI.updateCodingAgentProfiles(profiles);
        for (const [cmd, key] of [["update_settings", "newSettings"], ["save_settings_draft", "draft"]]) {
          const sent = JSON.parse(JSON.stringify(fake.lastCall(cmd)?.args?.[key]));
          expect(sent.agents[0].baseCommand).toBe("base --edited");
          expect(Object.prototype.hasOwnProperty.call(sent.agents[0], "command")).toBe(false);
          expect(sent.codingAgentProfiles.profilesByAgent.a.A.additionalArguments).toBe("--edited");
          expect(Object.prototype.hasOwnProperty.call(sent.codingAgentProfiles.profilesByAgent.a.A, "command")).toBe(false);
          expect(sent.agents[0].metadata).toEqual(metadata);
          expect(sent.codingAgentProfiles.profilesByAgent.a.A.metadata).toEqual(metadata);
        }
        const sentProfiles = JSON.parse(JSON.stringify(fake.lastCall("update_coding_agent_profiles")?.args?.profiles));
        expect(sentProfiles.profilesByAgent.a.A.additionalArguments).toBe("--edited");
        expect(Object.prototype.hasOwnProperty.call(sentProfiles.profilesByAgent.a.A, "command")).toBe(false);
        expect(edited.agents[0].command).toBe("base --edited");
        expect(profiles.profilesByAgent.a.A.command).toBe("--edited");
        expect(JSON.stringify(raw)).toBe(before);
      } finally {
        restore();
      }
    });

    it("writes exact base and profile text under canonical keys only through every whole-settings write", async () => {
      const ipc = await import("./ipc");
      const fake = new FakeTransport();
      fake.resolve("update_settings", undefined);
      fake.resolve("save_settings_draft", undefined);
      fake.resolve("update_coding_agent_profiles", undefined);
      const base = baseSettings();
      const settings = {
        ...base,
        agents: [
          { id: "a", label: "A", command: 'wrapper "C:/Program Files/agent.exe" --fixed', color: "blue", envs: [], isolatedHome: false },
          { id: "b", label: "B", command: " ", color: "red", envs: [], isolatedHome: false },
        ],
        watchers: { probe: { commands: ["claude"] } },
        codingAgentProfiles: {
          ...base.codingAgentProfiles,
          profilesByAgent: { a: {
            A: { enabled: true, command: ' --model "x y" ', env: {}, notes: "" },
            B: { enabled: false, command: "", env: {}, notes: "off" },
          } },
        },
      } as unknown as typeof base;
      const before = JSON.stringify(settings);
      const restore = ipc.__setTransportForTests(fake);
      try {
        await ipc.SettingsAPI.update(settings);
        await ipc.SettingsAPI.saveDraft(settings);
        await ipc.SettingsAPI.updateCodingAgentProfiles(settings.codingAgentProfiles);
        const sentProfilesList = [
          fake.lastCall("update_settings")?.args?.newSettings,
          fake.lastCall("save_settings_draft")?.args?.draft,
        ].map((sent) => {
          const wire = JSON.parse(JSON.stringify(sent));
          expect(wire.agents.map((agent: Record<string, unknown>) => agent.baseCommand))
            .toEqual(['wrapper "C:/Program Files/agent.exe" --fixed', " "]);
          for (const agent of wire.agents) expect(Object.keys(agent)).not.toContain("command");
          expect(wire.watchers).toEqual({ probe: { commands: ["claude"] } });
          return wire.codingAgentProfiles;
        });
        sentProfilesList.push(JSON.parse(JSON.stringify(fake.lastCall("update_coding_agent_profiles")?.args?.profiles)));
        for (const wire of sentProfilesList) {
          expect(wire.profilesByAgent).toEqual({ a: {
            A: { enabled: true, additionalArguments: ' --model "x y" ', env: {}, notes: "" },
            B: { enabled: false, additionalArguments: "", env: {}, notes: "off" },
          } });
          expect(wire.profileSlots).toEqual(base.codingAgentProfiles.profileSlots);
        }
        expect(JSON.stringify(settings)).toBe(before);
      } finally {
        restore();
      }
    });

    it("preserves partial absence, empty cells and legacy identity", async () => {
      const ipc = await import("./ipc");
      const fake = new FakeTransport();
      const restore = ipc.__setTransportForTests(fake);
      try {
        for (const fixture of [{}, { agents: [] }, { codingAgentProfiles: {} }, {
          agents: [{ id: "a", order: 2 }],
          codingAgentProfiles: { profilesByAgent: { a: { A: {}, B: { command: "old" } } } },
        }]) {
          const raw = response(fixture);
          fake.resolve("get_settings", raw);
          const observed: SettingsSnapshotProjection = await ipc.SettingsAPI.get();
          expect(observed).toBe(raw);
          expect(observed).toEqual(fixture);
        }
        const catalog = response([{ key: "a" }, { command: "old" }, {}]);
        fake.resolve("get_coding_agent_catalog", catalog);
        const observed: CodingAgentDefinitionProjection[] = await ipc.CodingAgentsAPI.getCatalog();
        expect(observed).toBe(catalog);
        for (const fixture of [{}, { catalog: [] }, { catalog }]) {
          const raw = response(fixture);
          fake.resolve("get_coding_agent_catalog_report", raw);
          const report: CatalogReportProjection = await ipc.CodingAgentsAPI.getCatalogReport();
          expect(report).toBe(raw);
        }
      } finally { restore(); }
    });

    it("copies only changed leaves and ancestors without mutating input", async () => {
      const ipc = await import("./ipc");
      const raw = response({
        agents: [{ id: "a", command: "old" }, { id: "b", baseCommand: "new" }],
        codingAgentProfiles: { profilesByAgent: {
          a: { A: { command: "old" }, B: {} },
          b: { A: { additionalArguments: "--new" }, B: { command: "--old" } },
        } }, metadata: { command: "untouched", additionalArguments: "metadata" },
      });
      const before = JSON.stringify(raw);
      const fake = new FakeTransport();
      fake.resolve("get_settings", raw);
      const restore = ipc.__setTransportForTests(fake);
      try {
        const observed: SettingsSnapshotProjection = await ipc.SettingsAPI.get();
        expect(observed).not.toBe(raw);
        expect(observed.agents).not.toBe(raw.agents);
        expect(observed.agents![0]).toBe(raw.agents[0]);
        expect(observed.agents![1]).toEqual({ id: "b", command: "new" });
        expect(observed.codingAgentProfiles).not.toBe(raw.codingAgentProfiles);
        const profiles = observed.codingAgentProfiles!.profilesByAgent!;
        expect(profiles).not.toBe(raw.codingAgentProfiles.profilesByAgent);
        expect(profiles.a).toBe(raw.codingAgentProfiles.profilesByAgent.a);
        expect(profiles.b).not.toBe(raw.codingAgentProfiles.profilesByAgent.b);
        expect(profiles.b.A).toEqual({ command: "--new" });
        expect(profiles.b.B).toBe(raw.codingAgentProfiles.profilesByAgent.b.B);
        expect(observed).toMatchObject({ metadata: raw.metadata });
        expect(JSON.stringify(raw)).toBe(before);
      } finally { restore(); }
    });

    it.each(["legacy", "canonical"].flatMap((shape) =>
      [undefined, "cid1:literal-pair-metadata"].flatMap((idHash) =>
        ["absent", "empty", "populated"].map((debug) => ({ shape, idHash, debug }))),
    ))("projects complete $shape backend fixtures with pair hash $idHash and $debug debug leaves through complete APIs", async ({ shape, idHash, debug }) => {
      const ipc = await import("./ipc");
      const cell: ProfileCellConfig = {
        command: "--model x", enabled: true, env: { KEY: "value" }, notes: "keep",
        ...(idHash === undefined ? {} : { id_hash: idHash }),
        ...(debug === "absent" ? {} : { id_hash_debug: debug === "empty" ? [] : [" Agent --base ", "KEY", " Value ", "KEY", "", " --model X ", "a", "", "Z", "Case"] }),
      };
      const agent = {
        id: "a", label: "Agent", color: "blue", command: "agent --base", envs: [], isolatedHome: false,
        id_hash: "cid1:literal-base-metadata",
        ...(debug === "absent" ? {} : { id_hash_debug: debug === "empty" ? [] : [" Agent --base ", "KEY", " Value ", "KEY", ""] }),
      };
      const definition: CodingAgentDefinition = {
        key: "a", label: "Agent", description: "Description", color: "blue", command: "agent --base",
        envs: [], isolatedHome: false, removable: true, updateCommands: ["update"], autoUpdate: false,
      };
      const expected: SettingsSnapshot = {
        ...settingsSnapshot(), agents: [agent], codingAgentProfiles: {
          ...baseSettings().codingAgentProfiles, profilesByAgent: { a: { A: cell } },
        },
      };
      const report: CatalogReport = { catalog: [definition], primaryProjectRoot: "C:/Project", sourcePath: "catalog.json", warnings: [], unavailable: null };
      const { command: base, ...agentRest } = agent;
      const { command: catalogBase, ...definitionRest } = definition;
      const { command: suffix, ...cellRest } = cell;
      const wireDefinition = shape === "legacy" ? definition : { ...definitionRest, baseCommand: catalogBase };
      // Wire arrays are literal inputs independent of the expected decoded arrays.
      const wireAgentDebug = debug === "absent" ? {} : { id_hash_debug: debug === "empty" ? [] : [" Agent --base ", "KEY", " Value ", "KEY", ""] };
      const wireCellDebug = debug === "absent" ? {} : { id_hash_debug: debug === "empty" ? [] : [" Agent --base ", "KEY", " Value ", "KEY", "", " --model X ", "a", "", "Z", "Case"] };
      const wire = {
        ...expected,
        agents: [shape === "legacy" ? { ...agent, ...wireAgentDebug } : { ...agentRest, ...wireAgentDebug, baseCommand: base }],
        codingAgentProfiles: {
          ...expected.codingAgentProfiles, profilesByAgent: { a: { A: shape === "legacy"
            ? { ...cell, ...wireCellDebug } : { ...cellRest, ...wireCellDebug, additionalArguments: suffix } } },
        },
      };
      const fake = new FakeTransport();
      fake.resolve("get_settings", response(wire));
      fake.resolve("get_coding_agent_catalog", response([wireDefinition]));
      fake.resolve("get_coding_agent_catalog_report", response({ ...report, catalog: [wireDefinition] }));
      fake.resolve("update_settings", undefined);
      fake.resolve("save_settings_draft", undefined);
      fake.resolve("update_coding_agent_profiles", undefined);
      const restore = ipc.__setTransportForTests(fake);
      try {
        const settings: SettingsSnapshot = await ipc.SettingsAPI.get();
        const catalog: CodingAgentDefinition[] = await ipc.CodingAgentsAPI.getCatalog();
        const decodedReport: CatalogReport = await ipc.CodingAgentsAPI.getCatalogReport();
        expect(settings).toEqual(expected);
        expect(catalog).toEqual([definition]);
        expect(decodedReport).toEqual(report);
        expect(settings.codingAgentProfiles.profilesByAgent.a.A.id_hash).toBe(idHash);
        await ipc.SettingsAPI.update(settings);
        await ipc.SettingsAPI.saveDraft(settings);
        await expect(ipc.SettingsAPI.updateCodingAgentProfiles(settings.codingAgentProfiles)).resolves.toBeUndefined();
        for (const sent of [
          fake.lastCall("update_settings")?.args?.newSettings,
          fake.lastCall("save_settings_draft")?.args?.draft,
        ]) {
          expect(sent).toEqual({
            ...expected, agents: [{ ...agentRest, baseCommand: base }],
            codingAgentProfiles: {
              ...expected.codingAgentProfiles,
              profilesByAgent: { a: { A: { ...cellRest, additionalArguments: suffix } } },
            },
          });
        }
        expect(Object.prototype.hasOwnProperty.call(settings.agents[0], "id_hash_debug")).toBe(debug !== "absent");
        expect(Object.prototype.hasOwnProperty.call(settings.codingAgentProfiles.profilesByAgent.a.A, "id_hash_debug")).toBe(debug !== "absent");
        const sentProfiles = [
          (fake.lastCall("update_settings")?.args?.newSettings as Record<string, unknown>).codingAgentProfiles,
          (fake.lastCall("save_settings_draft")?.args?.draft as Record<string, unknown>).codingAgentProfiles,
          fake.lastCall("update_coding_agent_profiles")?.args?.profiles,
        ];
        const { command, ...rest } = cell;
        for (const profiles of sentProfiles) {
          expect(profiles).toEqual({
            ...expected.codingAgentProfiles,
            profilesByAgent: { a: { A: { ...rest, additionalArguments: command } } },
          });
        }
        expect(settings.codingAgentProfiles.profilesByAgent.a.A).toEqual(cell);
      } finally { restore(); }
    });

    it("rejects own undefined text before API promotion", async () => {
      const ipc = await import("./ipc");
      const fake = new FakeTransport();
      const restore = ipc.__setTransportForTests(fake);
      try {
        // Own undefined survives structured objects; JSON cannot encode it.
        for (const pair of [{ baseCommand: undefined, command: "valid" }, { baseCommand: "valid", command: undefined }]) {
          fake.resolve("get_settings", { agents: [pair] });
          fake.resolve("get_coding_agent_catalog", [pair]);
          fake.resolve("get_coding_agent_catalog_report", { catalog: [pair] });
          await expect(ipc.SettingsAPI.get()).rejects.toThrow("must be strings");
          await expect(ipc.CodingAgentsAPI.getCatalog()).rejects.toThrow("must be strings");
          await expect(ipc.CodingAgentsAPI.getCatalogReport()).rejects.toThrow("must be strings");
        }
        for (const cell of [{ additionalArguments: undefined, command: "valid" }, { additionalArguments: "valid", command: undefined }]) {
          fake.resolve("get_settings", { codingAgentProfiles: { profilesByAgent: { a: { A: cell } } } });
          await expect(ipc.SettingsAPI.get()).rejects.toThrow("must be strings");
        }
      } finally { restore(); }
    });

    it.each([null, false, 12, [], {}])("rejects malformed either spelling %j even with a valid peer", async (bad) => {
      const ipc = await import("./ipc");
      const fake = new FakeTransport();
      const restore = ipc.__setTransportForTests(fake);
      try {
        for (const pair of [{ current: bad, command: "valid" }, { current: "valid", command: bad }]) {
          const base = fields(pair, "baseCommand");
          fake.resolve("get_settings", response({ ...settingsSnapshot(), agents: [{ id: "a", ...base }] }));
          fake.resolve("get_coding_agent_catalog", response([{ key: "a", ...base }]));
          fake.resolve("get_coding_agent_catalog_report", response({ catalog: [{ key: "a", ...base }] }));
          await expect(ipc.SettingsAPI.get()).rejects.toThrow("must be strings");
          await expect(ipc.CodingAgentsAPI.getCatalog()).rejects.toThrow("must be strings");
          await expect(ipc.CodingAgentsAPI.getCatalogReport()).rejects.toThrow("must be strings");
          fake.resolve("get_settings", response({
            ...settingsSnapshot(), agents: [],
            codingAgentProfiles: {
              ...baseSettings().codingAgentProfiles,
              profilesByAgent: { a: { A: fields(pair, "additionalArguments") } },
            },
          }));
          await expect(ipc.SettingsAPI.get()).rejects.toThrow("must be strings");
        }
      } finally {
        restore();
      }
    });
  });
});
