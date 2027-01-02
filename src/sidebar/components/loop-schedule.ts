export const presets = [
  { label: "Every 15 minutes", expr: "*/15 * * * *" },
  { label: "Weekdays at 09:00", expr: "0 9 * * 1-5" },
  { label: "Daily at 09:00", expr: "0 9 * * *" },
];

export const intervals = {
  minutes: [1, 2, 3, 4, 5, 6, 10, 12, 15, 20, 30],
  hours: [1, 2, 3, 4, 6, 8, 12],
};

export const weekdays = [
  { day: 1, label: "Mon", name: "lunes" },
  { day: 2, label: "Tue", name: "martes" },
  { day: 3, label: "Wed", name: "miércoles" },
  { day: 4, label: "Thu", name: "jueves" },
  { day: 5, label: "Fri", name: "viernes" },
  { day: 6, label: "Sat", name: "sábado" },
  { day: 0, label: "Sun", name: "domingo" },
];

export type Schedule =
  | { kind: "Every"; unit: keyof typeof intervals; count: number; minute: number }
  | { kind: "Daily"; time: string }
  | { kind: "Weekly"; time: string; days: number[] }
  | { kind: "Monthly"; time: string; day: number };

export const pad = (n: number) => String(n).padStart(2, "0");

function interval(field: string, unit: keyof typeof intervals) {
  if (field === "*") return 1;
  if (!/^\*\/[1-9]\d*$/.test(field)) return null;
  const n = Number(field.slice(2));
  return intervals[unit].includes(n) ? n : null;
}

function clockField(field: string, max: number) {
  return /^\d{1,2}$/.test(field) && Number(field) <= max ? Number(field) : null;
}

function parseEverySchedule(
  m: string,
  h: string,
  d: string,
  dow: string,
  minute: number | null,
): Schedule | null {
  if (d !== "*" || dow !== "*") return null;
  const minutes = interval(m, "minutes");
  if (minutes && h === "*") {
    return { kind: "Every", unit: "minutes", count: minutes, minute: 0 };
  }
  const hours = interval(h, "hours");
  if (hours && minute !== null) {
    return { kind: "Every", unit: "hours", count: hours, minute };
  }
  return null;
}

function parseMonthlyOrDailySchedule(d: string, time: string): Schedule | null {
  if (d === "*") return { kind: "Daily", time };
  if (/^[1-9]\d?$/.test(d) && Number(d) <= 31) {
    return { kind: "Monthly", day: Number(d), time };
  }
  return null;
}

function parseWeeklyDays(dow: string): number[] | null {
  if (dow === "1-5") return [1, 2, 3, 4, 5];
  if (!/^[0-6](,[0-6])*$/.test(dow)) return null;
  const days = dow.split(",").map(Number);
  return new Set(days).size === days.length ? days : null;
}

export function parseSchedule(expr: string): Schedule | null {
  const fields = expr.trim().split(/\s+/);
  const [m = "", h = "", d = "", month, dow = ""] = fields;
  if (fields.length !== 5 || month !== "*") return null;

  const minute = clockField(m, 59);
  const every = parseEverySchedule(m, h, d, dow, minute);
  if (every) return every;

  const hour = clockField(h, 23);
  if (minute === null || hour === null) return null;
  const time = `${pad(hour)}:${pad(minute)}`;
  if (dow === "*") return parseMonthlyOrDailySchedule(d, time);
  if (d !== "*") return null;

  const days = parseWeeklyDays(dow);
  return days ? { kind: "Weekly", time, days } : null;
}

export function scheduleExpr(schedule: Schedule): string {
  if (schedule.kind === "Every") {
    const step = schedule.count === 1 ? "*" : `*/${schedule.count}`;
    return schedule.unit === "minutes" ? `${step} * * * *` : `${schedule.minute} ${step} * * *`;
  }
  if (!schedule.time) return "";
  const [hour, minute] = schedule.time.split(":").map(Number);
  const day = schedule.kind === "Monthly" ? schedule.day : "*";
  const days = schedule.kind === "Weekly"
    ? [...new Set(schedule.days)].sort((a, b) => a - b).join(",")
    : "*";
  return `${minute} ${hour} ${day} * ${days}`;
}

function dayNames(days: number[]) {
  const names = weekdays.filter(({ day }) => days.includes(day)).map(({ name }) => name);
  if (names.join() === "lunes,martes,miércoles,jueves,viernes") return "De lunes a viernes";
  const label = names.length === 1
    ? names.join("")
    : `${names.slice(0, -1).join(", ")} y ${names.at(-1)}`;
  return label.charAt(0).toUpperCase() + label.slice(1);
}

export function scheduleSummary(expr: string): string {
  const schedule = parseSchedule(expr);
  if (!schedule) return "";
  switch (schedule.kind) {
    case "Every": {
      const { count, unit, minute } = schedule;
      if (unit === "minutes") return count === 1 ? "Cada minuto" : `Cada ${count} minutos`;
      const hours = count === 1 ? "Cada hora" : `Cada ${count} horas`;
      return `${hours} en el minuto ${pad(minute)}`;
    }
    case "Daily":
      return `Todos los días a las ${schedule.time}`;
    case "Weekly":
      return `${dayNames(schedule.days)} a las ${schedule.time}`;
    case "Monthly": {
      const suffix = schedule.day > 28 ? ", sólo en meses que lo tengan" : "";
      return `El día ${schedule.day} a las ${schedule.time}${suffix}`;
    }
  }
}
