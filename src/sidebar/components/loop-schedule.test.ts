import { describe, expect, it } from "vitest";
import { parseSchedule, presets, scheduleExpr, scheduleSummary } from "./loop-schedule";

function roundTrip(expr: string, canonical = expr) {
  const parsed = parseSchedule(expr);
  if (!parsed) throw new Error(`Could not parse ${expr}`);
  expect(scheduleExpr(parsed)).toBe(canonical);
  expect(parseSchedule(canonical)).toEqual(parsed);
}

describe("Loop schedules", () => {
  it("keeps the preset labels and expressions", () => {
    expect(presets).toEqual([
      { label: "Every 15 minutes", expr: "*/15 * * * *" },
      { label: "Weekdays at 09:00", expr: "0 9 * * 1-5" },
      { label: "Daily at 09:00", expr: "0 9 * * *" },
    ]);
  });

  it.each([1, 2, 3, 4, 5, 6, 10, 12, 15, 20, 30])("round trips every %i minutes", (n) => {
    const step = n === 1 ? "*" : `*/${n}`;
    roundTrip(`*/${n} * * * *`, `${step} * * * *`);
  });

  it.each([1, 2, 3, 4, 6, 8, 12])("round trips every %i hours at each minute option", (n) => {
    const step = n === 1 ? "*" : `*/${n}`;
    for (let m = 0; m < 60; m += 5) {
      roundTrip(`${m} */${n} * * *`, `${m} ${step} * * *`);
    }
  });

  it.each([
    ["* * * * *", "Cada minuto"],
    ["*/15 * * * *", "Cada 15 minutos"],
    ["0 * * * *", "Cada hora en el minuto 00"],
    ["0 */2 * * *", "Cada 2 horas en el minuto 00"],
    ["5 */2 * * *", "Cada 2 horas en el minuto 05"],
    ["59 */2 * * *", "Cada 2 horas en el minuto 59"],
    ["0 0 * * *", "Todos los días a las 00:00"],
    ["0 9 * * *", "Todos los días a las 09:00"],
    ["59 23 * * *", "Todos los días a las 23:59"],
    ["0 9 * * 0", "Domingo a las 09:00"],
    ["0 9 * * 1,3", "Lunes y miércoles a las 09:00"],
    ["0 9 * * 0,1,3", "Lunes, miércoles y domingo a las 09:00"],
    ["0 9 * * 1,2,3,4,5", "De lunes a viernes a las 09:00"],
  ])("summarizes %s", (expr, summary) => {
    roundTrip(expr);
    expect(scheduleSummary(expr)).toBe(summary);
  });

  it("recognizes weekdays, padding and whitespace without changing the input", () => {
    const expr = " 00  09 *\t* 1-5 ";
    roundTrip(expr, "0 9 * * 1,2,3,4,5");
    expect(scheduleSummary(expr)).toBe("De lunes a viernes a las 09:00");
    expect(scheduleExpr({ kind: "Weekly", time: "09:00", days: [3, 1, 0, 1] }))
      .toBe("0 9 * * 0,1,3");
  });

  it.each([1, 28, 29, 30, 31])("describes missing months for day %i", (day) => {
    const expr = `0 9 ${day} * *`;
    roundTrip(expr);
    const suffix = day > 28 ? ", sólo en meses que lo tengan" : "";
    expect(scheduleSummary(expr)).toBe(`El día ${day} a las 09:00${suffix}`);
  });

  it.each([
    "", "0 9 * *", "0 0 9 * * *", "60 9 * * *", "0 24 * * *", "-1 9 * * *",
    "0 9 0 * *", "0 9 32 * *", "0 9 * * 7", "0 9 * * 1,1", "0 9 * * 1,",
    "0 9 * * 1-3", "0 9 1 * 1", "0 9 * 1 *", "0 9 * * MON", "0.5 9 * * *",
    "*/0 * * * *", "*/7 * * * *", "0 */5 * * *", "60 */2 * * *", "*/15 9 * * *",
  ])("leaves %s opaque", (expr) => {
    expect(parseSchedule(expr)).toBeNull();
    expect(scheduleSummary(expr)).toBe("");
  });
});
