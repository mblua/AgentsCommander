// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import type { QuestionView } from "../shared/question-board";
import { splitLinks } from "./LinkedText";
import QuestionCard, { emptyCardUi } from "./QuestionCard";

const links = (text: string) =>
  splitLinks(text).filter((part) => part.href).map((part) => part.text);

describe("splitLinks", () => {
  it.each<[string, string[]]>([
    [
      "Ver http://127.0.0.1:5361/es/ y\nhttp://ac-omarchy.tail513f8e.ts.net:5361/es/",
      ["http://127.0.0.1:5361/es/", "http://ac-omarchy.tail513f8e.ts.net:5361/es/"],
    ],
    ["HTTPS://A.es/x.", ["HTTPS://A.es/x"]],
    ["(http://a.es/x_(y))", ["http://a.es/x_(y)"]],
    ["[doc](https://a.es/b?c=1&d=2#e), fin", ["https://a.es/b?c=1&d=2#e"]],
    [
      "**http://a.es/** “http://b.es/”, `http://c.es/`",
      ["http://a.es/", "http://b.es/", "http://c.es/"],
    ],
    [
      "_http://a.es/_ __http://b.es/__ ~~http://c.es/~~",
      ["http://a.es/", "http://b.es/", "http://c.es/"],
    ],
    ["http://a.es/。 （http://b.es/）", ["http://a.es/", "http://b.es/"]],
    [
      "http://a.es/,http://b.es/|http://c.es/",
      ["http://a.es/", "http://b.es/", "http://c.es/"],
    ],
    [
      "https://w.org/web/2020/http://a.es/ http://[::1]:80/x",
      ["https://w.org/web/2020/http://a.es/", "http://[::1]:80/x"],
    ],
    ["http://a.es/\u202Egnp.exe", ["http://a.es/"]],
    [
      "javascript:alert(1) file:///etc/passwd ftp://a.es data:text/html,x www.a.es mailto:a@b.c",
      [],
    ],
    ["http:// https://. http://) http://%", []],
    ["xhttp://a.es <b>http://a.es/</b>", ["http://a.es/"]],
    ["", []],
  ])("%j", (text, expected) => {
    expect(links(text)).toEqual(expected);
    expect(splitLinks(text).map((part) => part.text).join("")).toBe(text);
  });

  it("stays fast on the longest text the board accepts", () => {
    const text = "http://a" + ")".repeat(4000);
    const start = performance.now();
    const parts = splitLinks(text);
    expect(performance.now() - start).toBeLessThan(500);
    expect(parts[0]).toEqual({ text: "http://a", href: "http://a/" });
  });
});

let dispose: (() => void) | undefined;

afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.replaceChildren();
});

function mountCard(multiple: boolean) {
  const at = "2026-12-26T12:00:00Z";
  const q: QuestionView = {
    id: 1,
    ownerFqn: "p:room-1/agent",
    project: "p",
    room: "room-1",
    agent: "agent",
    question: "Title http://t.es/ <b>x</b>",
    level1: "Explanation (http://l1.es/).",
    level2: "Detail http://l2.es/",
    options: ["Open http://o.es/", "No"],
    multiple,
    blocking: false,
    state: "open",
    turn: "user",
    createdAt: at,
    closedAt: null,
    messages: [
      { id: 1, author: "agent", text: "Message http://m.es/", picked: [], createdAt: at },
      { id: 2, author: "user", text: "", picked: ["http://p.es/", "No"], createdAt: at },
    ],
  };
  const patch = vi.fn();
  const onToggle = vi.fn();
  const root = document.createElement("div");
  document.body.appendChild(root);
  dispose = render(() => (
    <QuestionCard
      q={q}
      ui={{ ...emptyCardUi(), open: true, level2: true, formOpen: true }}
      hidden={false}
      patch={patch}
      onToggle={onToggle}
      onSend={vi.fn()}
      onClose={vi.fn()}
      onReopen={vi.fn()}
    />
  ), root);
  return { root, patch, onToggle };
}

describe.each([false, true])("QuestionCard links, multiple %s", (multiple) => {
  it("shows every URL as a safe new-tab link and the rest as text", () => {
    const { root } = mountCard(multiple);
    const anchors = [...root.querySelectorAll("a")];
    expect(anchors.map((a) => a.getAttribute("href"))).toEqual([
      "http://t.es/", "http://l1.es/", "http://l2.es/",
      "http://m.es/", "http://p.es/", "http://o.es/",
    ]);
    for (const a of anchors) {
      expect(a.getAttribute("target")).toBe("_blank");
      expect(a.getAttribute("rel")).toBe("noopener noreferrer");
      expect(a.getAttribute("draggable")).toBe("false");
    }
    expect(root.querySelector("b")).toBeNull();
    expect(root.querySelector(".qb-title")!.textContent).toBe("Title http://t.es/ <b>x</b>");
    expect(root.querySelector(".qb-msg-picked")!.textContent).toBe("Chosen: http://p.es/ | No");
  });

  it("clicks a link without toggling the card or picking the option", () => {
    const { root, patch, onToggle } = mountCard(multiple);
    const onDocument = vi.fn();
    document.addEventListener("click", onDocument);
    try {
      const anchors = [...root.querySelectorAll("a")];
      expect(anchors).toHaveLength(6);
      anchors.forEach((a, i) => {
        a.click();
        expect(onDocument).toHaveBeenCalledTimes(i + 1);
      });
    } finally {
      document.removeEventListener("click", onDocument);
    }
    expect(onToggle).not.toHaveBeenCalled();
    expect(patch).not.toHaveBeenCalled();

    root.querySelector<HTMLElement>(".qb-title")!.click();
    expect(onToggle).toHaveBeenCalledTimes(1);
    root.querySelectorAll<HTMLElement>(".qb-options label span")[1].click();
    expect(patch).toHaveBeenCalledTimes(1);
  });
});
