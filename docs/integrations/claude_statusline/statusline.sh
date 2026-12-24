#!/usr/bin/env bash
# Claude Code status line: model · effort | ctx% | 5h% | 7d%
node -e '
const { readFileSync } = require("node:fs");
const present = x => x !== undefined && x !== null && x !== false;
const object = (x, name) => {
  if (x === undefined || x === null) return {};
  if (typeof x !== "object" || Array.isArray(x)) throw new Error(name + " must be an object");
  return x;
};
const text = (x, name) => {
  if (x === undefined || x === null) return "";
  if (typeof x !== "string") throw new Error(name + " must be a string");
  return x;
};
const color = (code, value) => "\x1b[" + code + "m" + value + "\x1b[0m";
const percent = x => {
  if (!present(x)) return color(2, "--");
  if (!Number.isFinite(x)) throw new Error("percentage must be a finite number");
  return color(x < 50 ? 32 : x < 80 ? 33 : 31, Math.floor(x) + "%");
};
const reset = (seconds, weekly) => {
  if (!present(seconds)) return "";
  if (!Number.isFinite(seconds)) throw new Error("resets_at must be a finite number");
  const date = new Date(seconds * 1000);
  if (!Number.isFinite(date.getTime())) throw new Error("invalid reset time");
  const day = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][date.getDay()];
  const pad = n => String(n).padStart(2, "0");
  const time = pad(date.getHours()) + ":" + pad(date.getMinutes());
  return color(2, " ↻" + (weekly ? day + " " : "") + time);
};
const limit = (x, label) => {
  if (present(x) && x !== 0 && x !== "") object(x, label);
  return " | " + label + " " + percent(x?.used_percentage) + reset(x?.resets_at, label === "7d");
};
try {
  const input = object(JSON.parse(readFileSync(0, "utf8")), "input");
  const workspace = object(input.workspace, "workspace");
  text(workspace.current_dir, "workspace.current_dir");
  const model = text(object(input.model, "model").display_name, "model.display_name");
  const effort = object(input.effort, "effort").level;
  if (present(effort) && typeof effort !== "string" && typeof effort !== "number") {
    throw new Error("effort.level must be a string or number");
  }
  const m = model + (present(effort) ? " · " + effort : "");
  const context = object(input.context_window, "context_window");
  const rates = object(input.rate_limits, "rate_limits");
  const row = m + " | ctx " + percent(context.used_percentage) +
    limit(rates.five_hour, "5h") + limit(rates.seven_day, "7d");
  process.stdout.write(row.replace(/\r/g, "") + "\n");
} catch (error) {
  process.stderr.write("statusline: " + error.message.replace(/[\r\n]+/g, " ") + "\n");
  process.exitCode = 1;
}
'
