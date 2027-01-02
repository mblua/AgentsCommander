import { describe, expect, it, vi } from "vitest";
import type { AgentConfig, AppSettings } from "../../shared/types";
import {
  mergeSettingsForSavePreservingProjects,
  saveSkillAwareDraft,
  withSkillSeedingChanges,
} from "./settings-save";
import { baseSettings } from "../../shared/testing/base-settings";
import type { TempRoomAgentChoice } from "../../shared/temp-rooms";
import type { TutorialSettings } from "../../shared/tutorial-settings";

function agent(overrides: Partial<AgentConfig> = {}): AgentConfig {
  return {
    id: "a1",
    label: "Agent",
    command: "claude",
    color: "#000000",
    envs: [],
    isolatedHome: false,
    ...overrides,
  };
}

// Mirrors the fix/526 AppSettings shape (e.g. requires alwaysShowSelectedWorkgroup),
// not the 4-tab branch's shape — kept in sync with the SettingsModal automation test.
function settings(overrides: Partial<AppSettings> = {}): AppSettings {
  return baseSettings({
    themeLight: true,
    soundsEnabled: true,
    teamIdleBeepEnabled: true,
    ...overrides,
    archivedProjectPaths: overrides.archivedProjectPaths ?? [],
  });
}

describe("mergeSettingsForSavePreservingProjects (G3 normalization)", () => {
  it(
    "drops an empty or whitespace-only instructionsFilename so the sentinel never persists",
    () => {
      const draft = settings({
        agents: [
          agent({ id: "empty", instructionsFilename: "" }),
          agent({ id: "spaces", instructionsFilename: "   " }),
          agent({ id: "absent", instructionsFilename: undefined }),
        ],
      });
      const merged = mergeSettingsForSavePreservingProjects(draft, settings());

      for (const a of merged.agents) {
        expect("instructionsFilename" in a).toBe(false);
      }
    }
  );

  it("trims and keeps a non-empty instructionsFilename", () => {
    const draft = settings({
      agents: [agent({ id: "set", instructionsFilename: "  TEAM.md  " })],
    });
    const merged = mergeSettingsForSavePreservingProjects(draft, settings());

    expect(merged.agents[0]?.instructionsFilename).toBe("TEAM.md");
  });

  it("preserves a clean instructionsFilename and unrelated agent fields untouched", () => {
    const draft = settings({
      agents: [agent({ id: "claude", command: "claude", instructionsFilename: "CLAUDE.md" })],
    });
    const merged = mergeSettingsForSavePreservingProjects(draft, settings());

    expect(merged.agents[0]).toEqual(
      agent({ id: "claude", command: "claude", instructionsFilename: "CLAUDE.md" }),
    );
  });

  it(
    "still adopts projectPaths/projectPath and archivedProjectPaths from the fresh settings",
    () => {
      const draft = settings({
        projectPath: "C:/stale",
        projectPaths: ["C:/stale"],
        archivedProjectPaths: ["C:/draft-archive"],
      });
      const fresh = settings({
        projectPath: "C:/fresh",
        projectPaths: ["C:/fresh", "C:/other"],
        archivedProjectPaths: ["C:/fresh-archive"],
      });
      const merged = mergeSettingsForSavePreservingProjects(draft, fresh);

      expect(merged.projectPath).toBe("C:/fresh");
      expect(merged.projectPaths).toEqual(["C:/fresh", "C:/other"]);
      expect(merged.archivedProjectPaths).toEqual(["C:/fresh-archive"]);
    }
  );
});

describe("mergeSettingsForSavePreservingProjects (configSeed normalization)", () => {
  it("drops an inactive configSeed so it never persists as a sentinel", () => {
    const draft = settings({
      agents: [
        agent({ id: "absent", configSeed: undefined }),
        agent({ id: "disabled", configSeed: { enabled: false, dest: ".claude" } }),
        agent({ id: "emptyDest", configSeed: { enabled: true, dest: "" } }),
        agent({ id: "spacesDest", configSeed: { enabled: true, dest: "   " } }),
      ],
    });
    const merged = mergeSettingsForSavePreservingProjects(draft, settings());

    for (const a of merged.agents) {
      expect("configSeed" in a).toBe(false);
    }
  });

  it("keeps an active configSeed, trims dest, and forces enabled true", () => {
    const draft = settings({
      agents: [agent({ id: "set", configSeed: { enabled: true, dest: "  .claude  " } })],
    });
    const merged = mergeSettingsForSavePreservingProjects(draft, settings());

    expect(merged.agents[0]?.configSeed).toEqual({ enabled: true, dest: ".claude" });
  });

  it("normalizes configSeed and instructionsFilename together without cross-talk", () => {
    const draft = settings({
      agents: [
        agent({
          id: "both",
          instructionsFilename: "  CLAUDE.md  ",
          configSeed: { enabled: true, dest: ".claude" },
        }),
      ],
    });
    const merged = mergeSettingsForSavePreservingProjects(draft, settings());

    expect(merged.agents[0]?.instructionsFilename).toBe("CLAUDE.md");
    expect(merged.agents[0]?.configSeed).toEqual({ enabled: true, dest: ".claude" });
  });
});

describe("mergeSettingsForSavePreservingProjects (backend normalization)", () => {
  it("drops absent, empty, and explicit Local backend objects", () => {
    const draft = settings({
      containerOptionsEnabled: true,
      agents: [
        agent({ id: "absent" }),
        agent({ id: "empty", backend: {} }),
        agent({ id: "local", backend: { kind: "localProcess" } }),
      ],
    });
    const merged = mergeSettingsForSavePreservingProjects(draft, settings());

    for (const a of merged.agents) {
      expect("backend" in a).toBe(false);
    }
  });

  it("keeps a container backend kind and trims the image", () => {
    const draft = settings({
      containerOptionsEnabled: true,
      agents: [
        agent({
          backend: {
            kind: "containerTransport",
            image: "  agentscommander/ac-claude:latest  ",
          },
        }),
      ],
    });
    const merged = mergeSettingsForSavePreservingProjects(draft, settings());

    expect(merged.agents[0]?.backend).toEqual({
      kind: "containerTransport",
      image: "agentscommander/ac-claude:latest",
    });
  });

  it("omits empty container images while preserving the container kind", () => {
    const draft = settings({
      containerOptionsEnabled: true,
      agents: [
        agent({ id: "empty", backend: { kind: "containerTransport", image: "" } }),
        agent({ id: "spaces", backend: { kind: "containerTransport", image: "   " } }),
      ],
    });
    const merged = mergeSettingsForSavePreservingProjects(draft, settings());

    expect(merged.agents[0]?.backend).toEqual({ kind: "containerTransport" });
    expect(merged.agents[1]?.backend).toEqual({ kind: "containerTransport" });
  });

  it("drops a Local backend even when the live draft has a hidden image", () => {
    const draft = settings({
      containerOptionsEnabled: true,
      agents: [
        agent({
          backend: {
            kind: "localProcess",
            image: "agentscommander/ac-claude:latest",
          },
        }),
      ],
    });
    const merged = mergeSettingsForSavePreservingProjects(draft, settings());

    expect(merged.agents[0]).not.toHaveProperty("backend");
  });
});

describe("mergeSettingsForSavePreservingProjects terminal snapshot ownership", () => {
  it("rebases the protected gate from fresh settings while preserving ordinary edits", () => {
    const modalSeed = settings({
      terminalSnapshotsEnabled: true,
      npmUpdateNotificationsEnabled: true,
    });
    const draft = settings({
      terminalSnapshotsEnabled: true,
      npmUpdateNotificationsEnabled: false,
    });
    const fresh = settings({
      terminalSnapshotsEnabled: false,
      npmUpdateNotificationsEnabled: true,
    });

    const merged = mergeSettingsForSavePreservingProjects(draft, fresh, modalSeed);

    expect(merged.terminalSnapshotsEnabled).toBe(false);
    expect(merged.npmUpdateNotificationsEnabled).toBe(false);
  });
});

describe("mergeSettingsForSavePreservingProjects webserver seed rebasing", () => {
  it("rebases unchanged stale modal webserver fields from fresh settings", () => {
    const modalSeed = settings({
      webServerEnabled: false,
      webServerPort: 8765,
      webServerBind: "127.0.0.1",
      npmUpdateNotificationsEnabled: true,
    });
    const draft = settings({
      webServerEnabled: false,
      webServerPort: 8765,
      webServerBind: "127.0.0.1",
      npmUpdateNotificationsEnabled: false,
    });
    const fresh = settings({
      webServerEnabled: true,
      webServerPort: 9000,
      webServerBind: "0.0.0.0",
      npmUpdateNotificationsEnabled: true,
    });

    const merged = mergeSettingsForSavePreservingProjects(draft, fresh, modalSeed);

    expect(merged.webServerEnabled).toBe(true);
    expect(merged.webServerPort).toBe(9000);
    expect(merged.webServerBind).toBe("0.0.0.0");
    expect(merged.npmUpdateNotificationsEnabled).toBe(false);
  });

  it(
    "keeps an intentional modal edit to one webserver field while rebasing unchanged fields",
    () => {
      const modalSeed = settings({
        webServerEnabled: false,
        webServerPort: 8765,
        webServerBind: "127.0.0.1",
      });
      const draft = settings({
        webServerEnabled: true,
        webServerPort: 8765,
        webServerBind: "127.0.0.1",
      });
      const fresh = settings({
        webServerEnabled: false,
        webServerPort: 9000,
        webServerBind: "0.0.0.0",
      });

      const merged = mergeSettingsForSavePreservingProjects(draft, fresh, modalSeed);

      expect(merged.webServerEnabled).toBe(true);
      expect(merged.webServerPort).toBe(9000);
      expect(merged.webServerBind).toBe("0.0.0.0");
    }
  );

  it("keeps two-argument behavior for backwards-compatible callers", () => {
    const draft = settings({
      webServerEnabled: false,
      webServerPort: 8765,
      webServerBind: "127.0.0.1",
    });
    const fresh = settings({
      webServerEnabled: true,
      webServerPort: 9000,
      webServerBind: "0.0.0.0",
    });

    const merged = mergeSettingsForSavePreservingProjects(draft, fresh);

    expect(merged.webServerEnabled).toBe(false);
    expect(merged.webServerPort).toBe(8765);
    expect(merged.webServerBind).toBe("127.0.0.1");
  });

  const telegramSetting = (value: boolean | undefined) => {
    const next = settings({ webServerSendUrlToTelegramOnStart: value });
    if (value === undefined) delete next.webServerSendUrlToTelegramOnStart;
    return next;
  };

  it.each<[boolean | undefined, boolean | undefined, boolean | undefined, boolean]>([
    [true, true, false, false],
    [undefined, true, false, false],
    [undefined, undefined, false, false],
    [false, false, undefined, true],
    [true, false, true, false],
    [undefined, false, true, false],
    [false, true, false, true],
  ])(
    "merges webServerSendUrlToTelegramOnStart seed=%s draft=%s fresh=%s -> %s",
    (seed, draft, fresh, expected) => {
      const merged = mergeSettingsForSavePreservingProjects(
        telegramSetting(draft),
        telegramSetting(fresh),
        telegramSetting(seed),
      );
      expect(merged.webServerSendUrlToTelegramOnStart).toBe(expected);
    },
  );

  it.each<[boolean | undefined, boolean, boolean | undefined]>([
    [false, true, false],
    [true, false, true],
    [undefined, false, undefined],
  ])(
    "keeps draft webServerSendUrlToTelegramOnStart=%s over fresh=%s in two-arg merge",
    (draft, fresh, expected) => {
      const merged = mergeSettingsForSavePreservingProjects(
        telegramSetting(draft),
        telegramSetting(fresh),
      );
      expect(merged.webServerSendUrlToTelegramOnStart).toBe(expected);
    },
  );
});

describe("mergeSettingsForSavePreservingProjects api-server seed rebasing", () => {
  it("rebases unchanged stale modal api-server fields from fresh settings", () => {
    const modalSeed = settings({
      apiServerPort: 8766,
      apiServerBind: "127.0.0.1",
      npmUpdateNotificationsEnabled: true,
    });
    const draft = settings({
      apiServerPort: 8766,
      apiServerBind: "127.0.0.1",
      npmUpdateNotificationsEnabled: false,
    });
    const fresh = settings({
      apiServerPort: 9876,
      apiServerBind: "0.0.0.0",
      npmUpdateNotificationsEnabled: true,
    });

    const merged = mergeSettingsForSavePreservingProjects(draft, fresh, modalSeed);

    expect(merged.apiServerPort).toBe(9876);
    expect(merged.apiServerBind).toBe("0.0.0.0");
    expect(merged.npmUpdateNotificationsEnabled).toBe(false);
  });

  it("keeps intentional modal edits to api-server fields", () => {
    const modalSeed = settings({
      apiServerPort: 8766,
      apiServerBind: "127.0.0.1",
    });
    const draft = settings({
      apiServerPort: 9000,
      apiServerBind: "0.0.0.0",
    });
    const fresh = settings({
      apiServerPort: 9876,
      apiServerBind: "::",
    });

    const merged = mergeSettingsForSavePreservingProjects(draft, fresh, modalSeed);

    expect(merged.apiServerPort).toBe(9000);
    expect(merged.apiServerBind).toBe("0.0.0.0");
  });

  // The context regex normalizer (plan SS9.3).
  //
  // The single most important test in this plan. The other three normalizers in this
  // file all trim; this one must not. Leading whitespace is a regex's column anchor,
  // and measured against regex 1.12.3 a trim turns the typed-in-the-input-box false
  // positive from None into Some(99) while the real statusline keeps reading fine -
  // so the damage is invisible in every normal case.
  it("keeps a pattern's literal leading spaces byte-for-byte (a_pattern_with_literal_leading_spaces_is_not_trimmed)", () => {
    const stored = String.raw`  Context [░█]+ (\d{1,3})%`;
    const draft = settings({ agents: [agent({ id: "claude", contextRegex: stored })] });

    const merged = mergeSettingsForSavePreservingProjects(draft, settings());

    expect(merged.agents[0]?.contextRegex).toBe(stored);
    expect(merged.agents[0]?.contextRegex?.startsWith("  ")).toBe(true);
  });

  it("round-trips a normal pattern unchanged (a_set_pattern_round_trips)", () => {
    const stored = String.raw`^ {2}Context [░█]+ (\d{1,3})%`;
    const draft = settings({ agents: [agent({ id: "claude", contextRegex: stored })] });

    const merged = mergeSettingsForSavePreservingProjects(draft, settings());

    expect(merged.agents[0]?.contextRegex).toBe(stored);
  });

  it("drops an empty pattern rather than persisting a sentinel (an_empty_pattern_is_dropped_not_persisted_as_a_sentinel)", () => {
    // Rust's skip_serializing_if = "Option::is_none" does NOT omit Some(""), so an
    // empty string here would persist as `"contextRegex": ""`.
    const draft = settings({ agents: [agent({ id: "empty", contextRegex: "" })] });

    const merged = mergeSettingsForSavePreservingProjects(draft, settings());

    expect("contextRegex" in (merged.agents[0] as object)).toBe(false);
  });

  it("drops a whitespace-only pattern (a_whitespace_only_pattern_is_dropped)", () => {
    // It cannot compile anyway (no capture group), so the sentinel rule is unaffected
    // and this does not weaken the no-trim guarantee above.
    const draft = settings({ agents: [agent({ id: "spaces", contextRegex: "   " })] });

    const merged = mergeSettingsForSavePreservingProjects(draft, settings());

    expect("contextRegex" in (merged.agents[0] as object)).toBe(false);
  });

  it(
    "leaves an agent without the field unchanged (an_agent_without_the_field_is_unchanged)",
    () => {
      const draft = settings({ agents: [agent({ id: "absent" })] });

      const merged = mergeSettingsForSavePreservingProjects(draft, settings());

      expect("contextRegex" in (merged.agents[0] as object)).toBe(false);
      expect(merged.agents[0]?.id).toBe("absent");
    }
  );
});

describe("mergeSettingsForSavePreservingProjects (response-close helpers)", () => {
  function savedHelpers(responseCloseHelpers?: AgentConfig["responseCloseHelpers"]) {
    const draft = settings({ agents: [agent({ responseCloseHelpers })] });
    return mergeSettingsForSavePreservingProjects(draft, settings()).agents[0];
  }

  it("does not save a list that is absent, empty or has only blank patterns", () => {
    const blank = [{ pattern: "", enabled: true }, { pattern: "  ", enabled: false }];
    for (const helpers of [undefined, [], blank]) {
      expect(savedHelpers(helpers)).not.toHaveProperty("responseCloseHelpers");
    }
  });

  it("keeps unreadable entries and the pattern text untrimmed, in order", () => {
    const unreadable = { pattern: "", enabled: true, scope: "all" };
    const rule = { pattern: " mcp-.* ", enabled: false };
    const saved = savedHelpers([7, { pattern: " ", enabled: true }, unreadable, rule]);
    expect(saved.responseCloseHelpers).toEqual([7, unreadable, rule]);
  });
});

describe("mergeSettingsForSavePreservingProjects (restart-resume fields)", () => {
  it("carries the three restart-resume fields through a save", () => {
    // The guard against the save path dropping an unknown key: all three are
    // set away from their fixture defaults, and all three must survive verbatim.
    const draft = settings({
      restartResumeWakeWorkingAgents: true,
      restartResumeOrchestratorPrompt: "orchestrator, carry on",
      restartResumeAgentPrompt: "replica, carry on",
    });

    const merged = mergeSettingsForSavePreservingProjects(draft, settings());

    expect(merged.restartResumeWakeWorkingAgents).toBe(true);
    expect(merged.restartResumeOrchestratorPrompt).toBe("orchestrator, carry on");
    expect(merged.restartResumeAgentPrompt).toBe("replica, carry on");
  });
});

describe("response close preference rebasing", () => {
  it("normalizes old snapshots and preserves unedited concurrent preferences and projects", () => {
    const seed = settings();
    const draft = settings({ responseCloseEnabled: true, responseCloseIdleSeconds: 60 });
    const fresh = settings({ responseCloseEnabled: false, responseCloseIdleSeconds: 120,
      projectPath: "C:/fresh", projectPaths: ["C:/fresh"], archivedProjectPaths: ["C:/archive"] });
    const merged = mergeSettingsForSavePreservingProjects(draft, fresh, seed);
    expect(merged.responseCloseEnabled).toBe(false);
    expect(merged.responseCloseIdleSeconds).toBe(120);
    expect(merged.projectPath).toBe("C:/fresh");
    expect(merged.projectPaths).toEqual(["C:/fresh"]);
    expect(merged.archivedProjectPaths).toEqual(["C:/archive"]);
    const defaults = mergeSettingsForSavePreservingProjects(settings(), settings(), seed);
    expect(defaults.responseCloseEnabled).toBe(true);
    expect(defaults.responseCloseIdleSeconds).toBe(60);
  });

  it("preserves explicit edits independently and normalizes absent fresh values", () => {
    const seed = settings({ responseCloseEnabled: true, responseCloseIdleSeconds: 120 });
    const edited = mergeSettingsForSavePreservingProjects(
      settings({ responseCloseEnabled: false, responseCloseIdleSeconds: 3600 }), settings(), seed);
    expect(edited.responseCloseEnabled).toBe(false);
    expect(edited.responseCloseIdleSeconds).toBe(3600);
    const unedited = mergeSettingsForSavePreservingProjects(seed, settings(), seed);
    expect(unedited.responseCloseEnabled).toBe(true);
    expect(unedited.responseCloseIdleSeconds).toBe(60);
    const mixed = mergeSettingsForSavePreservingProjects(
      settings({ responseCloseEnabled: false, responseCloseIdleSeconds: 120 }),
      settings({ responseCloseEnabled: true, responseCloseIdleSeconds: 90 }), seed);
    expect(mixed.responseCloseEnabled).toBe(false);
    expect(mixed.responseCloseIdleSeconds).toBe(90);
  });
});


describe.each([
  ["menuGuardEnabled", true],
  ["remoteAgentHelpEnabled", true],
  ["autoGenerateTaskTitle", true],
  ["ciActivityEnabled", true],
  ["ciActivityNotifyOrchestrator", true],
  ["branchStalenessEnabled", true],
  ["branchStalenessNotifyOrchestrator", true],
  ["coManagedEnabled", false],
  ["containerOptionsEnabled", false],
  ["codingAgentInstallEnabled", false],
  ["specBoardEnabled", false],
  ["webBrowserEnabled", false],
] as const)("feature flag %s", (key, fallback) => {
  function snapshot(value?: boolean) {
    const result: Partial<AppSettings> = settings({ [key]: value });
    if (value === undefined) delete result[key];
    return result as AppSettings;
  }

  const merge = mergeSettingsForSavePreservingProjects;
  it.each([false, true])("saves an edit from %s", (initial) => {
    const seed = snapshot(initial);
    expect(merge(snapshot(!initial), seed, seed)[key]).toBe(!initial);
    expect(merge(snapshot(!initial), snapshot(initial), null)[key]).toBe(!initial);
  });

  it.each([false, true])("preserves a concurrent change from %s", (initial) => {
    const fresh = snapshot(!initial);
    expect(merge(snapshot(initial), fresh, snapshot(initial))[key]).toBe(!initial);
    expect(merge(snapshot(), fresh, null)[key]).toBe(!initial);
  });

  it("compares defaults on reversion and omits absent fresh values", () => {
    const fresh = snapshot(!fallback);
    expect(merge(snapshot(fallback), fresh, snapshot())[key]).toBe(!fallback);
    expect(merge(snapshot(), fresh, snapshot(fallback))[key]).toBe(!fallback);
    expect(merge(snapshot(!fallback), snapshot(fallback), snapshot())[key]).toBe(!fallback);
    const unchanged = merge(snapshot(!fallback), snapshot(), snapshot(!fallback));
    expect(JSON.parse(JSON.stringify(unchanged))).not.toHaveProperty(key);
  });
});

describe("container visibility save ownership", () => {
  for (const flag of [undefined, false, true]) {
    for (const image of ["", "   ", "image:latest", "  image:latest  "]) {
      it("preserves backend/flag ownership: " + flag + "/" + JSON.stringify(image), () => {
        const backend = { kind: "containerTransport" as const, image };
        const draft = settings({ containerOptionsEnabled: flag, containerCredentialsFromHost: false,
          agents: [agent({ backend })], npmUpdateNotificationsEnabled: false });
        if (flag === undefined) delete draft.containerOptionsEnabled;
        const fresh = settings({ containerOptionsEnabled: flag !== true });
        const merged = mergeSettingsForSavePreservingProjects(draft, fresh, draft);
        expect(merged.containerOptionsEnabled).toBe(fresh.containerOptionsEnabled);
        expect(merged.containerCredentialsFromHost).toBe(false);
        expect(merged.npmUpdateNotificationsEnabled).toBe(false);
        if (flag !== true) expect(merged.agents[0]?.backend).toBe(backend);
        else expect(merged.agents[0]?.backend).toEqual(image.trim()
          ? { kind: "containerTransport", image: image.trim() } : { kind: "containerTransport" });
      });
    }
  }
  it("preserves an absent fresh flag and explicit local backend", () => {
    const backend = { kind: "localProcess" as const, image: "  keep  " };
    const fresh = settings();
    delete fresh.containerOptionsEnabled;
    const draft = settings({ agents: [agent({ backend })] });
    delete draft.containerOptionsEnabled;
    const merged = mergeSettingsForSavePreservingProjects(draft, fresh);
    expect(merged.containerOptionsEnabled).toBeUndefined();
    expect(merged.agents[0]?.backend).toBe(backend);
  });
});

 describe("room idle confirmation merge", () => {
  it.each([
    [15, 15, 60, 60], [15, 30, 60, 30],
    [undefined, undefined, 60, 60], [undefined, 15, undefined, 15],
    [15, undefined, undefined, 15],
  ])("merges seed=%s draft=%s fresh=%s to %s", (seed, draft, fresh, expected) => {
    expect(mergeSettingsForSavePreservingProjects(
      settings({ roomIdleConfirmationSeconds: draft }),
      settings({ roomIdleConfirmationSeconds: fresh }),
      settings({ roomIdleConfirmationSeconds: seed }),
    ).roomIdleConfirmationSeconds).toBe(expected);
  });
  it.each([undefined, 30])("retains a null-seed draft %s", (draft) => {
    expect(mergeSettingsForSavePreservingProjects(
      settings({ roomIdleConfirmationSeconds: draft }),
      settings({ roomIdleConfirmationSeconds: 60 }),
      null,
    ).roomIdleConfirmationSeconds).toBe(draft ?? 15);
  });
});

type WithTempRoom = AppSettings & { tempRoomAgent?: TempRoomAgentChoice };

describe("mergeSettingsForSavePreservingProjects outside-writer keys", () => {
  it("1. tempRoomAgent: draft none, fresh has one -> fresh's", () => {
    const draft = settings();
    const fresh: WithTempRoom = {
      ...settings(),
      tempRoomAgent: { agentId: "codex", requestedProfile: "A" },
    };
    const merged = mergeSettingsForSavePreservingProjects(draft, fresh, draft) as WithTempRoom;

    expect(merged.tempRoomAgent).toEqual({ agentId: "codex", requestedProfile: "A" });
  });

  it("2. tempRoomAgent: draft stale choice, fresh new choice -> fresh's", () => {
    const draft: WithTempRoom = {
      ...settings(),
      tempRoomAgent: { agentId: "claude", requestedProfile: null },
    };
    const fresh: WithTempRoom = {
      ...settings(),
      tempRoomAgent: { agentId: "codex", requestedProfile: "B" },
    };
    const merged = mergeSettingsForSavePreservingProjects(draft, fresh, draft) as WithTempRoom;

    expect(merged.tempRoomAgent).toEqual({ agentId: "codex", requestedProfile: "B" });
  });

  it("3. tempRoomAgent: draft has one, fresh none -> key omitted", () => {
    const draft: WithTempRoom = {
      ...settings(),
      tempRoomAgent: { agentId: "claude", requestedProfile: null },
    };
    const merged = mergeSettingsForSavePreservingProjects(draft, settings(), draft);

    expect("tempRoomAgent" in merged).toBe(false);
  });

  it("tutorial flags: fresh true wins over a stale false draft (#5228)", () => {
    const draft = { ...settings(), tutorialHintDismissed: false, teamTutorialCompleted: false };
    const fresh = { ...settings(), tutorialHintDismissed: true, teamTutorialCompleted: true };
    const merged = mergeSettingsForSavePreservingProjects(draft, fresh, draft) as AppSettings &
      TutorialSettings;

    expect(merged.tutorialHintDismissed).toBe(true);
    expect(merged.teamTutorialCompleted).toBe(true);
  });

  it("tutorial flags: absent everywhere read as false (#5228)", () => {
    const merged = mergeSettingsForSavePreservingProjects(settings(), settings(), settings()) as
      AppSettings & TutorialSettings;

    expect(merged.tutorialHintDismissed).toBe(false);
    expect(merged.teamTutorialCompleted).toBe(false);
  });

  it("4. layout: fresh width and side win with, without and with differing seed", () => {
    const draft = settings({ mainSidebarWidth: 250, mainSidebarSide: "left" });
    const fresh = settings({ mainSidebarWidth: 420, mainSidebarSide: "right" });
    const seeds = [draft, null, settings({ mainSidebarWidth: 300, mainSidebarSide: "right" })];

    for (const seed of seeds) {
      const merged = mergeSettingsForSavePreservingProjects(draft, fresh, seed);
      expect(merged.mainSidebarWidth).toBe(420);
      expect(merged.mainSidebarSide).toBe("right");
    }
  });

  it("5. zoom: fresh sidebar, terminal and main zoom win", () => {
    const draft = settings({ sidebarZoom: 1, terminalZoom: 1, mainZoom: 1 });
    const fresh = settings({ sidebarZoom: 1.2, terminalZoom: 1.3, mainZoom: 1.4 });
    const merged = mergeSettingsForSavePreservingProjects(draft, fresh, draft);

    expect(merged.sidebarZoom).toBe(1.2);
    expect(merged.terminalZoom).toBe(1.3);
    expect(merged.mainZoom).toBe(1.4);
  });

  it("6. geometry: fresh geometry wins; fresh without watchersGeometry -> undefined", () => {
    const geometry = { x: 1, y: 2, width: 300, height: 400 };
    const draft = settings({
      sidebarGeometry: null,
      terminalGeometry: null,
      watchersGeometry: { x: 9, y: 9, width: 10, height: 10 },
    });
    const fresh = settings({
      sidebarGeometry: geometry,
      terminalGeometry: geometry,
      watchersGeometry: geometry,
    });
    const merged = mergeSettingsForSavePreservingProjects(draft, fresh, draft);

    expect(merged.sidebarGeometry).toEqual(geometry);
    expect(merged.terminalGeometry).toEqual(geometry);
    expect(merged.watchersGeometry).toEqual(geometry);

    const { watchersGeometry: _drop, ...freshNoWatchers } = fresh;
    const merged2 = mergeSettingsForSavePreservingProjects(draft, freshNoWatchers, draft);
    expect(merged2.watchersGeometry).toBeUndefined();
  });

  it("7. sidebar prefs, onboarding and narrow-setter flags: fresh wins", () => {
    const draft = settings({
      alwaysShowSelectedWorkgroup: true,
      coordSortByActivity: false,
      onboardingDismissed: false,
      themeLight: false,
      mainResourceMonitorAttached: false,
    });
    const fresh = settings({
      alwaysShowSelectedWorkgroup: false,
      coordSortByActivity: true,
      onboardingDismissed: true,
      themeLight: true,
      mainResourceMonitorAttached: true,
    });
    const merged = mergeSettingsForSavePreservingProjects(draft, fresh, draft);

    expect(merged.alwaysShowSelectedWorkgroup).toBe(false);
    expect(merged.coordSortByActivity).toBe(true);
    expect(merged.onboardingDismissed).toBe(true);
    expect(merged.themeLight).toBe(true);
    expect(merged.mainResourceMonitorAttached).toBe(true);
  });

  it("9. autoSelfClearByAgent: deleted agent entry stays deleted", () => {
    const draft = settings({ autoSelfClearByAgent: { a: true, b: false } });
    const fresh = settings({ autoSelfClearByAgent: { b: false } });
    const merged = mergeSettingsForSavePreservingProjects(draft, fresh, draft);

    expect(merged.autoSelfClearByAgent).toEqual({ b: false });
  });

  it("8. control: modal-edited agents and responseCloseEnabled still come from draft", () => {
    const seed = settings({ agents: [agent({ id: "old" })], responseCloseEnabled: true });
    const draft = settings({ agents: [agent({ id: "new" })], responseCloseEnabled: false });
    const fresh = settings({ agents: [agent({ id: "disk" })], responseCloseEnabled: true });
    const merged = mergeSettingsForSavePreservingProjects(draft, fresh, seed);

    expect(merged.agents.map((a) => a.id)).toEqual(["new"]);
    expect(merged.responseCloseEnabled).toBe(false);
  });
});

describe("project skill seeding save", () => {
  const both = { questionBoard: true, selfHandoff: true };
  const boardOff = { questionBoard: false, selfHandoff: true };

  it("names no flags when the draft matches the effective defaults", () => {
    const draft = settings({ projectSkillSeeding: both });
    const payload = withSkillSeedingChanges(settings(), draft, settings());
    expect(payload.projectSkillSeeding.saveChanges).toStrictEqual({});
  });

  it("names only the changed self-handoff flag", () => {
    const draft = settings({ projectSkillSeeding: { ...both, selfHandoff: false } });
    const payload = withSkillSeedingChanges(draft, draft, settings());
    expect(payload.projectSkillSeeding.saveChanges).toStrictEqual({ selfHandoff: false });
  });

  it("sends the user's question-board change in either direction", () => {
    const on = settings({ projectSkillSeeding: both });
    const off = settings({ projectSkillSeeding: boardOff });
    const disable = withSkillSeedingChanges(on, off, on);
    const enable = withSkillSeedingChanges(off, on, off);
    expect(disable.projectSkillSeeding.saveChanges).toStrictEqual({ questionBoard: false });
    expect(enable.projectSkillSeeding.saveChanges).toStrictEqual({ questionBoard: true });
  });

  it("names both effective draft flags without a modal seed", () => {
    const draft = settings({ projectSkillSeeding: boardOff });
    const explicit = withSkillSeedingChanges(settings(), draft, null);
    const missing = withSkillSeedingChanges(settings(), undefined, null);
    expect(explicit.projectSkillSeeding.saveChanges).toStrictEqual(boardOff);
    expect(missing.projectSkillSeeding.saveChanges).toStrictEqual(both);
  });

  it("adds saveChanges to the IPC copy only", () => {
    const next = settings({ projectSkillSeeding: { ...boardOff } });
    const before = structuredClone(next);
    const payload = withSkillSeedingChanges(next, next, settings());
    expect(payload.projectSkillSeeding.saveChanges).toStrictEqual({ questionBoard: false });
    expect(next).toStrictEqual(before);
  });

  it("adopts the backend's flags after saving without retaining saveChanges", async () => {
    const next = settings({ projectSkillSeeding: both });
    const api = {
      saveDraft: vi.fn<(s: AppSettings) => Promise<void>>().mockResolvedValue(undefined),
      get: vi.fn(async () => settings({ projectSkillSeeding: boardOff })),
    };
    await saveSkillAwareDraft(next, settings(), settings(), api);
    expect(api.saveDraft).toHaveBeenCalledTimes(1);
    expect(api.saveDraft).toHaveBeenCalledBefore(api.get);
    expect(api.saveDraft.mock.calls[0][0].projectSkillSeeding).toStrictEqual({
      ...both, saveChanges: {},
    });
    expect(next.projectSkillSeeding).toStrictEqual(boardOff);
  });

  it("rejects without refreshing or changing next when the save fails", async () => {
    const next = settings({ projectSkillSeeding: { ...both } });
    const before = structuredClone(next);
    const api = {
      saveDraft: vi.fn().mockRejectedValue(new Error("save failed")),
      get: vi.fn(),
    };
    await expect(saveSkillAwareDraft(next, next, settings(), api)).rejects.toThrow("save failed");
    expect(api.get).not.toHaveBeenCalled();
    expect(next).toStrictEqual(before);
  });

  it("uses the committed draft as the next seed if refresh fails", async () => {
    const next = settings({ projectSkillSeeding: both });
    const draft = settings({ projectSkillSeeding: boardOff });
    const api = {
      saveDraft: vi.fn().mockResolvedValue(undefined),
      get: vi.fn().mockRejectedValue(new Error("refresh failed")),
    };
    await saveSkillAwareDraft(next, draft, settings(), api);
    expect(api.get).toHaveBeenCalledTimes(1);
    expect(next.projectSkillSeeding).toStrictEqual(boardOff);
    const retry = withSkillSeedingChanges(settings(), settings(), next);
    expect(retry.projectSkillSeeding.saveChanges).toStrictEqual({ questionBoard: true });
  });
});

it("sends touched commands only on Save and adopts the persisted map after retry", async () => {
  const draft = settings({ agentAutoUpdateByCommand: { codex: true, opencode: true } });
  const fresh = settings({ ...draft, mainSidebarWidth: 390 });
  const next = mergeSettingsForSavePreservingProjects(draft, fresh, draft);
  const saved = { codex: true, opencode: false };
  const api = {
    saveDraft: vi.fn(async (_payload: AppSettings) => {}),
    get: vi.fn(async () => settings({ agentAutoUpdateByCommand: saved })),
  };
  api.saveDraft.mockRejectedValueOnce(new Error("full"));
  const save = () => saveSkillAwareDraft(next, draft, draft, api, ["codex"]);
  await expect(save()).rejects.toThrow("full");
  expect(next.agentAutoUpdateByCommand.opencode).toBe(true);
  await save();
  expect(api.saveDraft).toHaveBeenCalledTimes(2);
  for (const [payload] of api.saveDraft.mock.calls) {
    expect(payload).toMatchObject({
      agentAutoUpdateEdits: ["codex"], mainSidebarWidth: 390,
      agentAutoUpdateByCommand: { codex: true, opencode: true },
    });
  }
  expect(next.agentAutoUpdateByCommand).toEqual(saved);
  for (const value of [draft, next, fresh]) {
    expect(value).not.toHaveProperty("agentAutoUpdateEdits");
  }
});

it("untouched legacy draft adopts a concurrent No without carrying edit metadata", async () => {
  const next = settings({ agentAutoUpdateByCommand: { codex: true } });
  const saveDraft = vi.fn(async (_payload: AppSettings) => {});
  await saveSkillAwareDraft(next, next, next, {
    saveDraft, get: async () => settings({ agentAutoUpdateByCommand: { codex: false } }),
  });
  expect(next.agentAutoUpdateByCommand.codex).toBe(false);
  expect(saveDraft.mock.calls[0]?.[0]).not.toHaveProperty("agentAutoUpdateEdits");
});
