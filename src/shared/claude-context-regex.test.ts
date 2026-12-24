import { expect, it } from "vitest";
import { CLAUDE_CONTEXT_REGEX, CLAUDE_WEEKLY_QUOTA_REGEX } from "./profile-utils";

it("pins the Claude context pattern shared with Rust", () => {
  expect(CLAUDE_CONTEXT_REGEX).toBe(
    String.raw`(?:^ {2}Context [░█]+|^.*?\[[^\]]+\] ctx|\| ctx) (\d{1,3})%|\| ctx --`,
  );
});

const screens: [string, number | undefined][] = [
  ["Opus 5.5 · high | ctx 12% | 5h -- | 7d 90% ↻Mon 12:00", 12],
  ["[Opus · high] ctx 7% | 7d 9%", 7],
  ["  Context ███░ 40%", 40],
  ["foo | ctx 99% [Opus · high] ctx 7% | 7d 9%", 7],
  ["foo [x] ctx -- [Opus · high] ctx 7%", 7],
  ["foo | ctx -- [Opus · high] ctx 7%", 7],
  ["demo ctx 99% (main) [Opus · high] ctx 7%", 7],
  ["[Opus] ctx --", undefined],
  ["❯ explica ctx 99%\nOpus 5.5 · high | ctx 1% | 5h --", 1],
  ["❯ explica ctx 99%", undefined],
  ["Opus | ctx 0% | 5h --", 0],
  ["[Opus] ctx 30% | 7d 9%", 30],
  ["[Opus] ctx 30% | 7d 9%\nOpus | ctx -- | 5h -- | 7d 9%", undefined],
  ["Opus |actx 5%", undefined],
  ["Opus | ctx 5", undefined],
  ["Opus | ctx 101%", undefined],
];

it.each(screens)("reads the lowest matching Claude row in %s", (screen, expected) => {
  const pattern = new RegExp(CLAUDE_CONTEXT_REGEX);
  const match = screen.split("\n").reverse().map(row => pattern.exec(row)).find(Boolean);
  const value = Number(match?.[1]);
  expect(value <= 100 ? value : undefined).toBe(expected);
  if (screen.includes("| ctx -- | 5h")) expect(match?.[0]).toBe("| ctx --");
  if (expected === undefined && !screen.includes("| ctx")) expect(match).toBeUndefined();
});

it("reads used weekly quota before the reset time", () => {
  expect(new RegExp(CLAUDE_WEEKLY_QUOTA_REGEX).exec("| 7d 90% ↻Mon 12:00")?.[1]).toBe("90");
});
