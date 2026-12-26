// What keeps the auto-hiding group rail out. Each hold has an owner, so a block of the rail
// that unmounts cannot release what another one holds.
import { createSignal } from "solid-js";

export type RailHoldReason = "drag" | "menu" | "dialog";

/** Owner of the holds that belong to the rail itself. Every other owner is a project path. */
export const WHOLE_RAIL = "";

const [holds, setHolds] = createSignal<ReadonlySet<string>>(new Set());

export function holdRail(owner: string, reason: RailHoldReason, held: boolean): void {
  const hold = `${reason}:${owner}`;
  setHolds((current) => {
    if (current.has(hold) === held) return current;
    const next = new Set(current);
    if (held) next.add(hold);
    else next.delete(hold);
    return next;
  });
}

/** Whether anything holds the rail or, with a reason, whether that does. */
export function railHeldBy(reason?: RailHoldReason): boolean {
  return [...holds()].some((hold) => !reason || hold.startsWith(`${reason}:`));
}
