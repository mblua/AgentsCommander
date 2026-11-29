// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import SessionItem from "./SessionItem";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  baseSettings,
  click,
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  session,
  waitFor,
} from "../../shared/testing/ui-harness";
import { settingsStore } from "../../shared/stores/settings";
import { sessionsStore } from "../stores/sessions";
import type { AgentConfig, AppSettings, CodingAgentProfilesConfig, Session } from "../../shared/types";

function agentConfig(id: string, label: string, command: string): AgentConfig {
  return {
    id,
    label,
    command,
    color: "#888888",
    envs: [],
    isolatedHome: false,
  };
}

// Vector order: codex first, claude second.
const TWO_AGENTS: AgentConfig[] = [
  agentConfig("codex", "Codex", "codex"),
  agentConfig("claude", "Claude Code", "claude"),
];

function profiles(
  labelsByAgent: CodingAgentProfilesConfig["profileLabelsByAgent"],
): CodingAgentProfilesConfig {
  return {
    schemaVersion: 2,
    profileSlots: { A: { label: "" }, B: { label: "" } },
    defaultProfileByAgent: {},
    profileLabelsByAgent: labelsByAgent,
    profilesByAgent: {},
  };
}

async function renderRow(
  sessionProps: Partial<Session>,
  settings: AppSettings,
  originProject?: string,
) {
  const fake = new FakeTransport();
  fake.resolve("get_settings", settings);
  const rendered = renderWithFakeTransport(
    () => (
      <SessionItem
        session={session(sessionProps)}
        isActive={false}
        originProject={originProject}
      />
    ),
    fake,
  );
  await settingsStore.load();
  return rendered;
}

function badge(root: ParentNode): HTMLElement {
  const el = root.querySelector<HTMLElement>(".profile-badge");
  if (!el) throw new Error("profile-badge not rendered");
  return el;
}

describe("SessionItem profile badge tooltip", () => {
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

  it("names the effective profile with the agent's OWN label", async () => {
    const settings = baseSettings({
      agents: TWO_AGENTS,
      codingAgentProfiles: profiles({ codex: { B: "turbo" } }),
    });
    const rendered = await renderRow(
      {
        agentId: "codex",
        agentLabel: "Codex",
        requestedProfile: "B",
        effectiveProfile: "B",
        profileFallbackApplied: false,
      },
      settings,
    );
    try {
      await waitFor(() => expect(badge(rendered.root).getAttribute("title")).toBe("B-TURBO"));
      // The badge glyph stays the bare letter; only the tooltip carries the name.
      expect(badge(rendered.root).textContent).toBe("B");
    } finally {
      rendered.cleanup();
    }
  });

  it("no longer inherits the first agent's label when the agent has none", async () => {
    const settings = baseSettings({ agents: TWO_AGENTS, codingAgentProfiles: profiles({ codex: { B: "turbo" } }) });
    const rendered = await renderRow({ agentId: "claude", agentLabel: "Claude Code", requestedProfile: "B", effectiveProfile: "B", profileFallbackApplied: false }, settings);
    try {
      // claude has no own and no legacy slot B label → the bare letter, never B-TURBO.
      await waitFor(() => {
        expect(badge(rendered.root).getAttribute("title")).toBe("B");
        expect(badge(rendered.root).textContent).toBe("B");
      });
    } finally {
      rendered.cleanup();
    }
  });

  it("stays independent once the agent sets its own label (editing claude never touches codex)", async () => {
    const settings = baseSettings({
      agents: TWO_AGENTS,
      codingAgentProfiles: profiles({ codex: { B: "turbo" }, claude: { B: "zen" } }),
    });
    const claudeRow = await renderRow(
      {
        agentId: "claude",
        agentLabel: "Claude Code",
        requestedProfile: "B",
        effectiveProfile: "B",
        profileFallbackApplied: false,
      },
      settings,
    );
    try {
      await waitFor(() => expect(badge(claudeRow.root).getAttribute("title")).toBe("B-ZEN"));
    } finally {
      claudeRow.cleanup();
    }
    // codex is unaffected by claude's own override.
    const codexRow = await renderRow(
      {
        agentId: "codex",
        agentLabel: "Codex",
        requestedProfile: "B",
        effectiveProfile: "B",
        profileFallbackApplied: false,
      },
      settings,
    );
    try {
      await waitFor(() => expect(badge(codexRow.root).getAttribute("title")).toBe("B-TURBO"));
    } finally {
      codexRow.cleanup();
    }
  });

  it("on a fallback badge, names the EFFECTIVE letter while the glyph keeps the arrow", async () => {
    const settings = baseSettings({
      agents: TWO_AGENTS,
      codingAgentProfiles: profiles({}),
    });
    const rendered = await renderRow(
      {
        agentId: "codex",
        agentLabel: "Codex",
        requestedProfile: "B",
        effectiveProfile: "A",
        profileFallbackApplied: true,
      },
      settings,
    );
    try {
      await waitFor(() => {
        // Glyph shows the requested->effective arrow.
        expect(badge(rendered.root).textContent).toBe("B->A");
        // Tooltip names the EFFECTIVE letter A; no A name resolves → bare "A".
        expect(badge(rendered.root).getAttribute("title")).toBe("A");
      });
    } finally {
      rendered.cleanup();
    }
  });

  it("resolves the effective letter's name on a fallback badge when one is set", async () => {
    const settings = baseSettings({
      agents: TWO_AGENTS,
      codingAgentProfiles: profiles({ codex: { A: "baseline" } }),
    });
    const rendered = await renderRow(
      {
        agentId: "codex",
        agentLabel: "Codex",
        requestedProfile: "B",
        effectiveProfile: "A",
        profileFallbackApplied: true,
      },
      settings,
    );
    try {
      await waitFor(() => {
        expect(badge(rendered.root).textContent).toBe("B->A");
        expect(badge(rendered.root).getAttribute("title")).toBe("A-BASELINE");
      });
    } finally {
      rendered.cleanup();
    }
  });
});

describe("SessionItem profile-outdated badge", () => {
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

  it("shows the Reload badge when profileOutdated is true", async () => {
    const settings = baseSettings({ agents: TWO_AGENTS, codingAgentProfiles: profiles({}) });
    const rendered = await renderRow(
      { agentId: "codex", agentLabel: "Codex", profileOutdated: true },
      settings,
    );
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector(".profile-outdated-badge")).not.toBeNull(),
      );
    } finally {
      rendered.cleanup();
    }
  });

  it("hides the Reload badge when profileOutdated is falsy", async () => {
    const settings = baseSettings({ agents: TWO_AGENTS, codingAgentProfiles: profiles({}) });
    const rendered = await renderRow(
      { agentId: "codex", agentLabel: "Codex", profileOutdated: false },
      settings,
    );
    try {
      // The agent badge renders, so the meta container is present; the outdated
      // badge specifically must not be. A later change moved the badge to the Coordinator
      // row's class pair.
      await waitFor(() =>
        expect(rendered.root.querySelector(".ac-discovery-badge.agent")).not.toBeNull(),
      );
      expect(rendered.root.querySelector(".profile-outdated-badge")).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });
});

// The badge must be one constant style in every row. jsdom does not apply
// sidebar.css, so the pin is on the emitted classes and attributes, which is what
// the CSS keys off: exactly `ac-discovery-badge agent`, no data-agent, no running.
describe("SessionItem coding-agent badge is style-invariant", () => {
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

  const CASES: { name: string; props: Partial<Session> }[] = [
    { name: "live session, preset label", props: { agentId: "codex", agentLabel: "Codex", status: "running" } },
    { name: "live session, custom label", props: { agentId: "claude", agentLabel: "Isolated Claude", status: "running" } },
    { name: "exited session", props: { agentId: "codex", agentLabel: "Codex", status: { exited: 0 } } },
    { name: "inactive member row", props: { id: "inactive-1", agentId: "codex", agentLabel: "Codex", status: { exited: 0 } } },
  ];

  for (const testCase of CASES) {
    it(`renders the same badge markup: ${testCase.name}`, async () => {
      const settings = baseSettings({ agents: TWO_AGENTS, codingAgentProfiles: profiles({}) });
      const rendered = await renderRow(testCase.props, settings);
      try {
        await waitFor(() =>
          expect(rendered.root.querySelector(".ac-discovery-badge.agent")).not.toBeNull(),
        );
        const el = rendered.root.querySelector<HTMLElement>(".ac-discovery-badge.agent")!;
        expect(el.className).toBe("ac-discovery-badge agent");
        expect(el.hasAttribute("data-agent")).toBe(false);
        expect(el.classList.contains("running")).toBe(false);
        expect(el.classList.contains("agent-badge")).toBe(false);
        expect(rendered.root.querySelector(".agent-badge")).toBeNull();
      } finally {
        rendered.cleanup();
      }
    });
  }
});

// The agent name is now a chip inside the row's badge strip, and the
// strip itself renders unconditionally. jsdom applies no stylesheet, so every
// pin here is on the emitted DOM: the chip's text and title, its position in
// the strip, its double-click, and the voice states that suppress its
// neighbours but never the chip.
describe("SessionItem identity chip", () => {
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
    vi.restoreAllMocks();
  });

  const CTX_PATTERN = "Context left until auto-compact: (\\d+)%";
  const MAXIMAL_ID = "chip-1";

  function chipSettings(): AppSettings {
    return baseSettings({
      agents: [
        { ...agentConfig("codex", "Codex", "codex"), contextRegex: CTX_PATTERN },
        agentConfig("claude", "Claude Code", "claude"),
      ],
      codingAgentProfiles: profiles({}),
    });
  }

  // Every gate of the strip lit at once: without this the suppression
  // assertions below are vacuously true on a fixture that renders no chips.
  const MAXIMAL_ROW: Partial<Session> = {
    id: MAXIMAL_ID,
    agentId: "codex",
    agentLabel: "Codex",
    effectiveProfile: "B",
    profileOutdated: true,
    isCoordinator: true,
    status: "running",
    gitRepos: [
      { label: "repo-a", sourcePath: "C:\\repo-a", branch: "main", dirty: false },
      { label: "repo-b", sourcePath: "C:\\repo-b", branch: "dev", dirty: false },
    ],
  };

  it("renders the strip in the fixed order with the chip after the drift badge", async () => {
    sessionsStore.setSessionContext(MAXIMAL_ID, 42);
    const rendered = await renderRow(MAXIMAL_ROW, chipSettings());
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector(".ctx-badge")).not.toBeNull(),
      );
      const strip = rendered.root.querySelector(".session-item-meta")!;
      const classNames = Array.from(strip.children).map((el) => el.className);
      expect(classNames).toEqual([
        "profile-outdated-badge",
        "agent-name-chip",
        "ac-discovery-badge agent",
        "profile-badge",
        "ctx-badge",
        "session-item-branches",
      ]);
      // Nothing added and nothing removed: today's five plus the chip.
      expect(new Set(classNames.filter((c) => c !== "agent-name-chip"))).toEqual(
        new Set([
          "profile-outdated-badge",
          "ac-discovery-badge agent",
          "profile-badge",
          "ctx-badge",
          "session-item-branches",
        ]),
      );
    } finally {
      rendered.cleanup();
    }
  });

  // D12. Branch A is the extractProjectName branch, which strips the appended
  // "@project" suffix BY LENGTH; branch B is the lastIndexOf("/") fallback.
  const CHIP_CASES: {
    name: string;
    workingDirectory: string;
    originProject?: string;
    text: string;
    displayed: string;
  }[] = [
    {
      name: "branch A, clean",
      workingDirectory: "D:\\proj\\.ac\\__agent_dev-rust",
      text: "dev-rust",
      displayed: "dev-rust@proj",
    },
    {
      name: "branch B, @ in a discarded parent",
      workingDirectory: "D:\\work\\foo@bar\\baz",
      text: "baz",
      displayed: "foo@bar/baz",
    },
    {
      name: "branch B, @ inside the kept segment",
      workingDirectory: "D:\\work\\bar\\foo@baz",
      text: "foo@baz",
      displayed: "bar/foo@baz",
    },
    {
      name: "branch A, @ in both halves",
      workingDirectory: "D:\\p@q\\.ac\\__agent_a@b",
      text: "a@b",
      displayed: "a@b@p@q",
    },
    {
      name: "branch A, originProject overrides the path project",
      workingDirectory: "D:\\proj\\.ac\\__agent_dev@x",
      originProject: "p@q",
      text: "dev@x",
      displayed: "dev@x@p@q",
    },
  ];

  for (const chipCase of CHIP_CASES) {
    it(`carries the bare identity and the full tooltip: ${chipCase.name}`, async () => {
      const rendered = await renderRow(
        { id: "chip-name", workingDirectory: chipCase.workingDirectory },
        chipSettings(),
        chipCase.originProject,
      );
      try {
        const chip = rendered.root.querySelector<HTMLElement>(".agent-name-chip")!;
        expect(chip).not.toBeNull();
        expect(chip.textContent).toBe(chipCase.text);
        expect(chip.getAttribute("title")).toBe(
          `${chipCase.displayed}\n${chipCase.workingDirectory}`,
        );
        expect(rendered.root.querySelector(".session-item-name")).toBeNull();
        expect(rendered.root.querySelector(".name-prefix")).toBeNull();
      } finally {
        rendered.cleanup();
      }
    });
  }

  it("opens the agent modal on a chip double click and leaves the selection alone", async () => {
    const rendered = await renderRow(
      { id: "chip-dbl", workingDirectory: "C:\\repos\\demo" },
      chipSettings(),
    );
    // OpenAgentModal's debounced search effect is created above its early
    // return, so it invokes search_repos even though the repo list never
    // renders; FakeTransport throws on an unregistered command.
    rendered.fake.resolve("search_repos", []);
    try {
      const activeBefore = sessionsStore.activeId;
      expect(document.querySelector(".modal-overlay")).toBeNull();
      const chip = rendered.root.querySelector(".agent-name-chip")!;
      chip.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, cancelable: true }));
      await waitFor(() =>
        expect(document.querySelector(".modal-overlay")).not.toBeNull(),
      );
      expect(sessionsStore.activeId).toBe(activeBefore);
    } finally {
      rendered.cleanup();
    }
  });

  // D8: every term of voiceQuiet(), including the non-session-scoped micError().
  type VoiceRecorder = typeof import("../../shared/voice-recorder")["voiceRecorder"];
  const VOICE_CASES: { name: string; install: (vr: VoiceRecorder) => void }[] = [
    {
      name: "recording",
      install: (vr) => { vi.spyOn(vr, "recordingSessionId").mockReturnValue(MAXIMAL_ID); },
    },
    {
      name: "transcribing",
      install: (vr) => { vi.spyOn(vr, "processingSessionId").mockReturnValue(MAXIMAL_ID); },
    },
    {
      name: "auto-executing",
      install: (vr) => { vi.spyOn(vr, "autoExecuteSessionId").mockReturnValue(MAXIMAL_ID); },
    },
    {
      name: "typing warning",
      install: (vr) => { vi.spyOn(vr, "typingWarnSessionId").mockReturnValue(MAXIMAL_ID); },
    },
    {
      name: "mic error",
      install: (vr) => { vi.spyOn(vr, "micError").mockReturnValue("Microphone unavailable"); },
    },
  ];

  for (const voiceCase of VOICE_CASES) {
    it(`keeps the chip and suppresses every status chip while ${voiceCase.name}`, async () => {
      const { voiceRecorder } = await vi.importActual<
        typeof import("../../shared/voice-recorder")
      >("../../shared/voice-recorder");
      voiceCase.install(voiceRecorder);
      sessionsStore.setSessionContext(MAXIMAL_ID, 42);

      const rendered = await renderRow(MAXIMAL_ROW, chipSettings());
      try {
        const strip = rendered.root.querySelector(".session-item-meta");
        expect(strip).not.toBeNull();
        expect(strip!.querySelectorAll(".agent-name-chip")).toHaveLength(1);
        expect(strip!.querySelector(".ac-discovery-badge.agent")).toBeNull();
        expect(strip!.querySelector(".profile-badge")).toBeNull();
        expect(strip!.querySelector(".ctx-badge")).toBeNull();
        expect(strip!.querySelector(".profile-outdated-badge")).toBeNull();
        expect(strip!.querySelector(".session-item-branches")).toBeNull();
      } finally {
        rendered.cleanup();
      }
    });
  }

  it("renders the strip and the chip on an inactive row with no agent label", async () => {
    const rendered = await renderRow(
      { id: "inactive-1", status: { exited: 0 } },
      chipSettings(),
    );
    try {
      const strip = rendered.root.querySelector(".session-item-meta");
      expect(strip).not.toBeNull();
      expect(strip!.querySelectorAll(".agent-name-chip")).toHaveLength(1);
      expect(strip!.querySelector(".ac-discovery-badge.agent")).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });
});

describe("SessionItem tier badge", () => {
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

  const tierSettings = () => baseSettings({ agents: TWO_AGENTS, codingAgentProfiles: profiles({}) });

  it("renders the label-tier badge text and title", async () => {
    const rendered = await renderRow(
      { id: "tier-1", agentId: "codex", agentLabel: "Codex", requestedProfile: "B", effectiveProfile: "B", profileFallbackApplied: false, matchTier: "labelAndLetter" },
      tierSettings(),
    );
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="session.tier-1.tierBadge"]')).not.toBeNull(),
      );
      const tier = rendered.root.querySelector<HTMLElement>('[data-ac-testid="session.tier-1.tierBadge"]')!;
      expect(tier.textContent).toBe("B·name");
      expect(tier.getAttribute("title")).toBe(
        "Matched by coding-agent name, not by configuration. Effective profile: B.",
      );
    } finally {
      rendered.cleanup();
    }
  });

  // No onClick and no stopPropagation (plan rule), so a click bubbles to the row
  // exactly as a click on the arrow badge does: the tier badge adds no action.
  it("is a plain span, not a control, and a click on it acts like a click on the arrow badge", async () => {
    const rendered = await renderRow(
      { id: "tier-2", agentId: "codex", agentLabel: "Codex", requestedProfile: "B", effectiveProfile: "B", profileFallbackApplied: false, matchTier: "commandAndLetter" },
      tierSettings(),
    );
    rendered.fake.resolve("switch_session", undefined);
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="session.tier-2.tierBadge"]')).not.toBeNull(),
      );
      const tier = rendered.root.querySelector<HTMLElement>('[data-ac-testid="session.tier-2.tierBadge"]')!;
      expect(tier.tagName).toBe("SPAN");
      expect(tier.hasAttribute("role")).toBe(false);
      expect(tier.hasAttribute("tabindex")).toBe(false);
      const arrow = rendered.root.querySelectorAll<HTMLElement>(".profile-badge")[0];
      expect(arrow).not.toBe(tier);
      rendered.fake.clearCalls();
      click(arrow);
      await Promise.resolve();
      const viaArrow = rendered.fake.calls.map((call) => call.cmd);
      rendered.fake.clearCalls();
      click(tier);
      await Promise.resolve();
      expect(rendered.fake.calls.map((call) => call.cmd)).toEqual(viaArrow);
      expect(viaArrow).toEqual(["switch_session"]);
    } finally {
      rendered.cleanup();
    }
  });

  it("renders both badges, the arrow badge first, when fallback and a weak tier both apply", async () => {
    const rendered = await renderRow(
      { id: "tier-3", agentId: "codex", agentLabel: "Codex", requestedProfile: "A", effectiveProfile: "B", profileFallbackApplied: true, matchTier: "labelAndLetter" },
      tierSettings(),
    );
    try {
      await waitFor(() =>
        expect(rendered.root.querySelectorAll(".profile-badge")).toHaveLength(2),
      );
      const badges = rendered.root.querySelectorAll<HTMLElement>(".profile-badge");
      expect(badges[0].textContent).toBe("A->B");
      expect(badges[1].textContent).toBe("B·name");
      expect(badges[1].getAttribute("data-ac-testid")).toBe("session.tier-3.tierBadge");
    } finally {
      rendered.cleanup();
    }
  });
});

describe("SessionItem orphan notice", () => {
  let cleanupDom: (() => void) | null = null;

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
    sessionsStore.resetOrphanNoticesForTests();
  });

  afterEach(() => {
    cleanupDom?.();
    cleanupDom = null;
    resetUiStoresForTests();
    sessionsStore.resetOrphanNoticesForTests();
    document.body.replaceChildren();
  });

  const noticeSettings = () => baseSettings({ agents: TWO_AGENTS, codingAgentProfiles: profiles({}) });
  const adopted = (id: string): Partial<Session> => ({
    id,
    agentId: "codex",
    agentLabel: "Codex",
    requestedProfile: "B",
    effectiveProfile: "B",
    profileFallbackApplied: false,
    matchTier: "labelAndLetter",
  });

  it("an adopted session renders the notice text", async () => {
    const rendered = await renderRow(adopted("orphan-1"), noticeSettings());
    try {
      const notice = rendered.root.querySelector<HTMLElement>('[data-ac-testid="session.orphan-1.orphanNotice"]');
      expect(notice).not.toBeNull();
      expect(notice!.querySelector(".orphan-notice-text")!.textContent).toBe(
        "Saved coding agent not found. Using Codex B, same name.",
      );
      expect(notice!.parentElement!.classList.contains("session-item-info")).toBe(true);
      expect(notice!.parentElement!.lastElementChild).toBe(notice);
    } finally {
      rendered.cleanup();
    }
  });

  it("dismissing removes the notice and does not switch the session", async () => {
    const rendered = await renderRow(adopted("orphan-2"), noticeSettings());
    rendered.fake.resolve("switch_session", undefined);
    try {
      const dismiss = rendered.root.querySelector<HTMLElement>(
        '[data-ac-testid="session.orphan-2.orphanNotice.dismiss"]',
      );
      expect(dismiss).not.toBeNull();
      expect(dismiss!.getAttribute("aria-label")).toBe("Dismiss notice");
      rendered.fake.clearCalls();
      click(dismiss!);
      await Promise.resolve();
      expect(rendered.root.querySelector('[data-ac-testid="session.orphan-2.orphanNotice"]')).toBeNull();
      expect(rendered.fake.calls.map((call) => call.cmd)).toEqual([]);
    } finally {
      rendered.cleanup();
    }
  });

  it("a session with no tier renders no notice node", async () => {
    const rendered = await renderRow({ ...adopted("orphan-3"), matchTier: null }, noticeSettings());
    try {
      expect(rendered.root.querySelector(".orphan-notice")).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  // Reuses this block's DOM and store lifecycle.
  describe("row keyboard access", () => {
    const press = (el: Element, key: string) =>
      el.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
    const row = (root: ParentNode, id: string) =>
      root.querySelector<HTMLElement>(`[data-ac-testid="session.${id}"]`)!;
    const switches = (rendered: Awaited<ReturnType<typeof renderRow>>) =>
      rendered.fake.calls.filter((call) => call.cmd === "switch_session");

    it("Enter and Space on the proxy switch the session once, like a click", async () => {
      const rendered = await renderRow({ id: "kb-1" }, baseSettings());
      rendered.fake.resolve("switch_session", undefined);
      try {
        const proxy = row(rendered.root, "kb-1").firstElementChild as HTMLElement;
        expect(proxy.classList.contains("ac-row-key-proxy")).toBe(true);
        for (const act of [() => press(proxy, "Enter"), () => press(proxy, " "), () => click(row(rendered.root, "kb-1"))]) {
          rendered.fake.clearCalls();
          act();
          await waitFor(() => expect(switches(rendered)).toHaveLength(1));
        }
      } finally {
        rendered.cleanup();
      }
    });

    it("Enter on the nested telegram and close buttons does not activate the row", async () => {
      const rendered = await renderRow({ id: "kb-2" }, baseSettings());
      rendered.fake.resolve("switch_session", undefined);
      try {
        const r = row(rendered.root, "kb-2");
        rendered.fake.clearCalls();
        for (const sel of [".session-item-telegram", ".session-item-close"]) {
          const btn = r.querySelector<HTMLElement>(sel)!;
          expect(btn).not.toBeNull();
          press(btn, "Enter");
          press(btn, " ");
        }
        await Promise.resolve();
        expect(switches(rendered)).toHaveLength(0);
      } finally {
        rendered.cleanup();
      }
    });

    it("an inactive row has no key proxy", async () => {
      const rendered = await renderRow({ id: "inactive-kb-3" }, baseSettings());
      try {
        expect(row(rendered.root, "inactive-kb-3").querySelector(".ac-row-key-proxy")).toBeNull();
      } finally {
        rendered.cleanup();
      }
    });
  });
});
