import { describe, expect, it } from "vitest";
import {
  ANTIGRAVITY_CONTEXT_REGEX,
  ANTIGRAVITY_WEEKLY_QUOTA_REGEX,
  CLAUDE_CONTEXT_REGEX,
  CLAUDE_WEEKLY_QUOTA_REGEX,
  CODEX_CONTEXT_REGEX,
  CODEX_WEEKLY_QUOTA_REGEX,
  defaultQuotaSourceForNewAgent,
  orphanNoticeKey,
  sessionOrphanNotice,
  sessionProfileBadge,
  sessionTierBadge,
  suggestedContextRegex,
  suggestedQuotaSource,
} from "./profile-utils";

describe("suggestedQuotaSource (weekly quota, codex kind)", () => {
  const row = "ctx 10% | 5h 3% | 7d 28%";
  const claude = { kind: "screenRegex", pattern: CLAUDE_WEEKLY_QUOTA_REGEX };
  const codex = { kind: "screenRegexRemaining", pattern: CODEX_WEEKLY_QUOTA_REGEX };
  const codexRow =
    "Context 52% used \u00b7 weekly 87% left \u00b7 " + "258K window \u00b7 GPT-6-Sol low";

  it("suggested_quota_source_returns_the_claude_kind_and_pattern_for_a_claude_command", () => {
    expect(suggestedQuotaSource("claude")).toEqual(claude);
    expect(suggestedQuotaSource("C:\\tools\\claude.exe --model opus")).toEqual(claude);
  });

  it("suggested_quota_source_unwraps_cmd_slash_c", () => {
    expect(suggestedQuotaSource("cmd.exe /c claude")).toEqual(claude);
    expect(suggestedQuotaSource("cmd /C claude.cmd")).toEqual(claude);
  });

  it("suggested_quota_source_returns_null_for_pi", () => {
    for (const command of ["pi", ""]) {
      expect(suggestedQuotaSource(command)).toBeNull();
    }
  });

  it("codex commands suggest the remaining kind", () => {
    expect(suggestedQuotaSource("codex")).toEqual(codex);
    expect(suggestedQuotaSource("C:\\tools\\codex.exe --model x")).toEqual(codex);
    expect(suggestedQuotaSource("cmd.exe /c codex")).toEqual(codex);
    expect(suggestedQuotaSource("cmd /C codex.cmd")).toEqual(codex);
  });

  it("an unknown or empty command suggests nothing", () => {
    expect(suggestedQuotaSource("")).toBeNull();
    expect(suggestedQuotaSource("   ")).toBeNull();
    expect(suggestedQuotaSource("npm run dev")).toBeNull();
  });

  it("the codex pattern is the forty stored bytes", () => {
    expect(CODEX_WEEKLY_QUOTA_REGEX).toHaveLength(40);
    expect(CODEX_WEEKLY_QUOTA_REGEX.includes(String.raw`\u00b7`)).toBe(true);
  });

  it("the codex pattern reads the real statusline row as eighty-seven remaining", () => {
    const re = new RegExp(CODEX_WEEKLY_QUOTA_REGEX);
    expect(re.exec(codexRow)?.[1]).toBe("87");
    expect(re.exec("Context 52% used \u00b7 weekly 87%")).toBeNull();
    expect(re.exec("Context 0% used \u00b7 Weekly 100% left")?.[1]).toBe("100");
  });

  it("defaultQuotaSourceForNewAgent seeds codex and never claude", () => {
    const codex = { kind: "screenRegexRemaining", pattern: CODEX_WEEKLY_QUOTA_REGEX };
    expect(defaultQuotaSourceForNewAgent("codex")).toEqual(codex);
    expect(defaultQuotaSourceForNewAgent("C:\\tools\\codex.exe --model x")).toEqual(codex);
    expect(defaultQuotaSourceForNewAgent("cmd /c codex")).toEqual(codex);
    // Claude gains no new default.
    expect(defaultQuotaSourceForNewAgent("claude")).toBeNull();
    expect(defaultQuotaSourceForNewAgent("cmd /c claude")).toBeNull();
    expect(defaultQuotaSourceForNewAgent("")).toBeNull();
    expect(defaultQuotaSourceForNewAgent("npm run dev")).toBeNull();
  });

  it("the quota suggestion reads only the executable stem", () => {
    expect(suggestedQuotaSource("echo claude")).toBeNull();
    expect(suggestedQuotaSource("echo codex")).toBeNull();
    expect(suggestedQuotaSource("cmd.exe /c echo codex")).toBeNull();
    expect(suggestedContextRegex("echo claude")).toBe(CLAUDE_CONTEXT_REGEX);
    expect(suggestedContextRegex("echo codex")).toBe(CODEX_CONTEXT_REGEX);
  });

  it("the_claude_quota_pattern_extracts_28_from_a_real_statusline_row", () => {
    expect(new RegExp(CLAUDE_WEEKLY_QUOTA_REGEX).exec(row)?.[1]).toBe("28");
  });

  it("the_claude_quota_pattern_fails_closed_on_a_truncated_row", () => {
    expect(new RegExp(CLAUDE_WEEKLY_QUOTA_REGEX).exec("ctx 10% | 5h 3% | 7d 2")).toBeNull();
  });

  it("the_claude_quota_pattern_does_not_match_the_five_hour_field", () => {
    const match = new RegExp(CLAUDE_WEEKLY_QUOTA_REGEX).exec(row);
    expect(match).not.toBeNull();
    expect(match?.[1]).not.toBe("3");
  });
});

describe("sessionTierBadge (weak-tier profile match)", () => {
  const LABEL_TITLE = "Matched by coding-agent name, not by configuration. Effective profile: B.";
  const CMD_TITLE = "Matched by command, not by name or configuration. Effective profile: B.";

  it("hash tier adds no second badge", () => {
    expect(sessionTierBadge({ effectiveProfile: "B", matchTier: "hash" })).toBeNull();
  });

  it("label tier renders the middle-dot name form with the label tooltip", () => {
    const tier = sessionTierBadge({ effectiveProfile: "B", matchTier: "labelAndLetter" });
    expect(tier).toEqual({ text: "B·name", title: LABEL_TITLE });
    expect(tier!.text.codePointAt(1)).toBe(0x00b7);
    expect(tier!.text).toHaveLength(6);
  });

  it("command tier renders the middle-dot cmd form with the command tooltip", () => {
    const tier = sessionTierBadge({ effectiveProfile: "B", matchTier: "commandAndLetter" });
    expect(tier).toEqual({ text: "B·cmd", title: CMD_TITLE });
    expect(tier!.text.codePointAt(1)).toBe(0x00b7);
  });

  it("the two tier tooltips are not equal", () => {
    const label = sessionTierBadge({ effectiveProfile: "B", matchTier: "labelAndLetter" });
    const cmd = sessionTierBadge({ effectiveProfile: "B", matchTier: "commandAndLetter" });
    expect(label!.title).not.toBe(cmd!.title);
  });

  it("an unknown original letter does not change the text", () => {
    for (const matchTier of ["labelAndLetter", "commandAndLetter"] as const) {
      const unknown = sessionTierBadge({
        effectiveProfile: "B",
        matchTier,
        originalProfileLetter: null,
      } as Parameters<typeof sessionTierBadge>[0]);
      const known = sessionTierBadge({
        effectiveProfile: "B",
        matchTier,
        originalProfileLetter: "A",
      } as Parameters<typeof sessionTierBadge>[0]);
      expect(known).toEqual(unknown);
      expect(known!.text).not.toContain("A");
      expect(known!.text).not.toContain("->");
    }
  });

  it("an absent tier returns null", () => {
    expect(sessionTierBadge({ effectiveProfile: "B" })).toBeNull();
  });

  it("a null tier returns null", () => {
    expect(sessionTierBadge({ effectiveProfile: "B", matchTier: null })).toBeNull();
  });

  it("an unrecognised tier string returns null", () => {
    expect(
      sessionTierBadge({ effectiveProfile: "B", matchTier: "localId" as unknown as "hash" }),
    ).toBeNull();
  });

  it("a weak tier with no effective letter returns null", () => {
    expect(sessionTierBadge({ effectiveProfile: null, matchTier: "labelAndLetter" })).toBeNull();
    expect(sessionTierBadge({ effectiveProfile: "", matchTier: "commandAndLetter" })).toBeNull();
  });

  it("the existing fallback badge is unaffected", () => {
    expect(
      sessionProfileBadge({
        requestedProfile: "A",
        effectiveProfile: "B",
        profileFallbackApplied: true,
        matchTier: "labelAndLetter",
      } as Parameters<typeof sessionProfileBadge>[0]),
    ).toBe("A->B");
  });
});

describe("sessionOrphanNotice", () => {
  const base = { agentLabel: "Codex", effectiveProfile: "B" };

  it("labelAndLetter renders the name clause", () => {
    expect(sessionOrphanNotice({ ...base, matchTier: "labelAndLetter" })).toEqual({
      text: "Saved coding agent not found. Using Codex B, same name.",
    });
  });

  it("commandAndLetter renders the command clause", () => {
    expect(sessionOrphanNotice({ ...base, matchTier: "commandAndLetter" })).toEqual({
      text: "Saved coding agent not found. Using Codex B, same command.",
    });
  });

  it("the two clauses differ", () => {
    const byName = sessionOrphanNotice({ ...base, matchTier: "labelAndLetter" });
    const byCommand = sessionOrphanNotice({ ...base, matchTier: "commandAndLetter" });
    expect(byName!.text).not.toBe(byCommand!.text);
  });

  it("hash with a different saved letter renders the configuration clause", () => {
    expect(sessionOrphanNotice({ ...base, matchTier: "hash", originalProfileLetter: "A" })).toEqual(
      { text: "Saved coding agent not found. Using Codex B, same configuration." },
    );
  });

  it("hash with the same letter renders nothing", () => {
    expect(
      sessionOrphanNotice({ ...base, matchTier: "hash", originalProfileLetter: "B" }),
    ).toBeNull();
  });

  it("hash with no saved letter renders nothing", () => {
    expect(
      sessionOrphanNotice({ ...base, matchTier: "hash", originalProfileLetter: null }),
    ).toBeNull();
    expect(sessionOrphanNotice({ ...base, matchTier: "hash" })).toBeNull();
    expect(
      sessionOrphanNotice({ ...base, matchTier: "hash", originalProfileLetter: "" }),
    ).toBeNull();
  });

  it("an absent tier returns null", () => {
    expect(sessionOrphanNotice({ ...base })).toBeNull();
  });

  it("a null tier returns null", () => {
    expect(sessionOrphanNotice({ ...base, matchTier: null })).toBeNull();
  });

  it("an unrecognised tier string returns null", () => {
    const tier = "localId" as unknown as "hash";
    expect(
      sessionOrphanNotice({ ...base, matchTier: tier, originalProfileLetter: "A" }),
    ).toBeNull();
    const inherited = "toString" as unknown as "hash";
    expect(sessionOrphanNotice({ ...base, matchTier: inherited })).toBeNull();
  });

  it("no effective letter returns null", () => {
    expect(
      sessionOrphanNotice({
        agentLabel: "Codex",
        effectiveProfile: null,
        matchTier: "labelAndLetter",
      }),
    ).toBeNull();
  });

  it("no agent label returns null", () => {
    expect(
      sessionOrphanNotice({ agentLabel: null, effectiveProfile: "B", matchTier: "labelAndLetter" }),
    ).toBeNull();
  });

  it("sessionProfileBadge is unchanged for a session with a weak tier", () => {
    const withTier = {
      requestedProfile: "A",
      effectiveProfile: "B",
      profileFallbackApplied: true,
      matchTier: "commandAndLetter",
      agentLabel: "Codex",
    } as Parameters<typeof sessionProfileBadge>[0];
    expect(sessionProfileBadge(withTier)).toBe("A->B");
  });

  it("the tier badge reads the English name suffix", () => {
    const byName = sessionTierBadge({ effectiveProfile: "B", matchTier: "labelAndLetter" })!;
    expect(byName.text).toBe("B\u00b7name");
    expect(byName.text.codePointAt(1)).toBe(0x00b7);
    const byCommand = sessionTierBadge({ effectiveProfile: "B", matchTier: "commandAndLetter" })!;
    expect(byCommand.text).toBe("B\u00b7cmd");
    expect(byCommand.text.codePointAt(1)).toBe(0x00b7);
  });
});

describe("orphanNoticeKey", () => {
  it("joins the working directory and the agent id", () => {
    const key = orphanNoticeKey({ workingDirectory: "C:\\proj\\agent", agentId: "codex" });
    expect(key).toBe("C:\\proj\\agent\u001fcodex");
    expect(key!.codePointAt("C:\\proj\\agent".length)).toBe(0x1f);
  });

  it("returns null for a missing or empty part", () => {
    expect(orphanNoticeKey({ workingDirectory: "C:\\proj", agentId: null })).toBeNull();
    expect(orphanNoticeKey({ workingDirectory: "C:\\proj", agentId: "" })).toBeNull();
    expect(orphanNoticeKey({ workingDirectory: "", agentId: "codex" })).toBeNull();
  });

  it("distinguishes two agents in one directory and one agent in two directories", () => {
    expect(orphanNoticeKey({ workingDirectory: "C:\\proj", agentId: "codex" })).not.toBe(
      orphanNoticeKey({ workingDirectory: "C:\\proj", agentId: "claude" }),
    );
    expect(orphanNoticeKey({ workingDirectory: "C:\\proj", agentId: "codex" })).not.toBe(
      orphanNoticeKey({ workingDirectory: "C:\\other", agentId: "codex" }),
    );
  });
});

describe("Antigravity indicator suggestions", () => {
  it.each([
    "agy",
    "antigravity",
    "AGY --yolo",
    "Antigravity --flag",
    '"C:\\Program Files\\Antigravity\\agy.exe" --yolo',
    '"/opt/Agent Tools/antigravity" --flag',
    "agy.cmd",
    "antigravity.bat",
    "agy.com",
    "agy.any-extension",
    "cmd /c agy",
    "cmd.exe /C antigravity.exe --flag",
  ])("recognizes executable %s without adding defaults", (command) => {
    expect(suggestedContextRegex(command)).toBe(ANTIGRAVITY_CONTEXT_REGEX);
    expect(suggestedQuotaSource(command)).toEqual({
      kind: "screenRegex",
      pattern: ANTIGRAVITY_WEEKLY_QUOTA_REGEX,
    });
    expect(defaultQuotaSourceForNewAgent(command)).toBeNull();
  });
  it.each([
    "",
    "agy-helper",
    "antigravity-pro",
    "echo agy",
    "cmd /c echo agy",
    "myalias",
    "npm exec agy",
    "bash -c agy",
    "other --provider antigravity",
  ])("rejects non-executable identification %s", (command) => {
    expect(suggestedContextRegex(command)).toBeNull();
    expect(suggestedQuotaSource(command)).toBeNull();
  });
  it("reads the footer and weekly with later context clipped", () => {
    const footer = "5h: 1% (4h 17m) | weekly 10% used (4d 5h) | Ctx: 0%";
    expect(new RegExp(ANTIGRAVITY_CONTEXT_REGEX).exec(footer)?.[1]).toBe("0");
    expect(new RegExp(ANTIGRAVITY_WEEKLY_QUOTA_REGEX).exec(footer)?.[1]).toBe("10");
    expect(new RegExp(ANTIGRAVITY_WEEKLY_QUOTA_REGEX).exec(footer.slice(0, -2))?.[1]).toBe("10");
  });
  it.each([0, 10, 100, 101])("captures displayed %i without range validation", (value) => {
    expect(new RegExp(ANTIGRAVITY_CONTEXT_REGEX).exec("Ctx: " + value + "%")?.[1]).toBe(
      String(value),
    );
    expect(new RegExp(ANTIGRAVITY_WEEKLY_QUOTA_REGEX).exec("Weekly " + value + "% used")?.[1]).toBe(
      String(value),
    );
  });
  it.each([ANTIGRAVITY_CONTEXT_REGEX, ANTIGRAVITY_WEEKLY_QUOTA_REGEX])(
    "requires a complete label and percentage on one row: %s",
    (pattern) => {
      const context = pattern === ANTIGRAVITY_CONTEXT_REGEX;
      const label = context ? "Ctx:" : "weekly";
      const suffix = context ? "%" : "% used";
      const re = new RegExp(pattern);
      for (const row of [
        "5h: 10%",
        label + " 100",
        label + " 10",
        label.slice(0, -1),
        label + " 1.5" + suffix,
        label + "\n10" + suffix,
        label.slice(0, -1) + "\n" + label.slice(-1) + " 10" + suffix,
      ])
        expect(re.exec(row), row).toBeNull();
      expect(re.exec(label + " 10" + suffix)?.[1]).toBe("10");
    },
  );
  it.each([
    "weekly: 10%",
    "weekly: 10% used",
    "weekly 10%",
    "weekly 10% use",
    "weekly 10%\nused",
    "weekly 10% u\nsed",
    "10% used",
  ])("rejects ambiguous or clipped weekly reading %s", (row) => {
    expect(new RegExp(ANTIGRAVITY_WEEKLY_QUOTA_REGEX).exec(row)).toBeNull();
  });
  it("reads complete labels on separate physical rows independently", () => {
    const weeklyRow = "weekly 10% used (4d 5h)";
    const contextRow = "Ctx: 0%";
    expect(new RegExp(ANTIGRAVITY_WEEKLY_QUOTA_REGEX).exec(weeklyRow)?.[1]).toBe("10");
    expect(new RegExp(ANTIGRAVITY_CONTEXT_REGEX).exec(contextRow)?.[1]).toBe("0");
    expect(new RegExp(ANTIGRAVITY_WEEKLY_QUOTA_REGEX).exec(contextRow)).toBeNull();
    expect(new RegExp(ANTIGRAVITY_CONTEXT_REGEX).exec(weeklyRow)).toBeNull();
  });
});
