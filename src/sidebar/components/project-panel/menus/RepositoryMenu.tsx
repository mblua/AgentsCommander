import { For, Show, createEffect, createSignal, on } from "solid-js";
import { Portal } from "solid-js/web";
import type { SessionRepo } from "../../../../shared/types";
import { WindowAPI, ReposAPI } from "../../../../shared/ipc";
import { isTauri } from "../../../../shared/platform";
import {
  githubBranchUrl,
  githubRepoUrl,
  parseGithubRemote,
  type GithubRepoRef,
} from "../../../../shared/github-url";
import type { RepositoryPosition } from "./MenuPosition";

interface RepositoryMenuProps {
  position: RepositoryPosition;
  openRepoFolder: (path: string) => Promise<void>;
}

export function createRepositoryMenu({ openRepoFolder, position }: RepositoryMenuProps) {
  const {
    closeRepoFlyout,
    closeReplicaCtxMenu,
    replicaCtxMenu,
    cancelRepoFlyoutClose,
    repoFlyout,
    setRepoFlyoutElement,
    repoFlyoutPos,
    cancelReplicaCtxMenuClose,
    scheduleRepoFlyoutClose,
    scheduleReplicaCtxMenuClose,
    repoAnchor,
    focusRepoTriggerQuietly,
    openRepoFlyout,
    repoFocusSuppressed,
    focusFirstRepoFlyoutItem,
  } = position;

  const [repoRemotes, setRepoRemotes] = createSignal<Record<string, GithubRepoRef | null>>({});
  let repoRemotesGen = 0;
  const browseSupported = () => isTauri;

  const resolveRepoRemotes = (repos: SessionRepo[]) => {
    const gen = ++repoRemotesGen;
    setRepoRemotes({});
    if (!browseSupported()) return;
    const paths = Array.from(
      new Set(repos.map((repo) => repo.sourcePath).filter((path) => !!path)),
    );
    for (const path of paths) {
      void ReposAPI.gitRemoteUrl(path)
        .then((remote) => {
          if (gen !== repoRemotesGen) return;
          setRepoRemotes((prev) => ({ ...prev, [path]: parseGithubRemote(remote) }));
        })
        .catch((err) => {
          if (gen !== repoRemotesGen) return;
          console.debug("[repo-browse] git_remote_url failed:", err);
          setRepoRemotes((prev) => ({ ...prev, [path]: null }));
        });
    }
  };

  type RepoBrowseItem = { id: "main" | "branch"; label: string; url: string };
  const repoBrowseItems = (repo: SessionRepo | null): RepoBrowseItem[] => {
    if (!browseSupported() || !repo) return [];
    const ref = repoRemotes()[repo.sourcePath];
    if (!ref) return []; // undefined = resolving, null = no GitHub remote
    const items: RepoBrowseItem[] = [
      { id: "main", label: "Browse Main", url: githubRepoUrl(ref) },
    ];
    const branch = repo.branch?.trim();
    if (branch && branch !== "main" && branch !== "master" && branch !== "HEAD") {
      const url = githubBranchUrl(ref, branch);
      if (url) items.push({ id: "branch", label: "Browse Branch", url });
    }
    return items;
  };

  const openRepoBrowse = async (url: string) => {
    closeRepoFlyout();
    closeReplicaCtxMenu();
    try {
      await WindowAPI.openExternal(url);
    } catch (e) {
      console.error("Failed to open repo in browser:", e);
    }
  };
  const openRepoBrowseItem = (url: string) => {
    void openRepoBrowse(url);
  };

  createEffect(() => {
    if (replicaCtxMenu()) return;
    closeRepoFlyout();
    repoRemotesGen++;
    setRepoRemotes({});
  });

  const renderRepoBrowseFlyout = (repos: () => SessionRepo[], testIdPrefix: () => string) => {
    const liveRepo = (): SessionRepo | null => {
      const fly = repoFlyout();
      if (!fly) return null;
      const candidate = repos()[fly.index];
      return candidate && candidate.sourcePath === fly.sourcePath ? candidate : null;
    };

    createEffect(
      on(
        () => (repoFlyout() ? liveRepo() : null),
        (repo) => {
          if (repoFlyout() && !repo) closeRepoFlyout();
        },
        { defer: true },
      ),
    );

    return (
      <Portal>
        <Show when={repoFlyout() && liveRepo()}>
          {(repo) => (
            <div
              class="session-context-flyout"
              role="none"
              ref={setRepoFlyoutElement}
              style={{ left: `${repoFlyoutPos().x}px`, top: `${repoFlyoutPos().y}px` }}
              onMouseEnter={() => {
                cancelRepoFlyoutClose();
                cancelReplicaCtxMenuClose(); // Still inside the menu
              }}
              onMouseLeave={() => {
                scheduleRepoFlyoutClose();
                scheduleReplicaCtxMenuClose(); // Re-armed; the menu cancels it on re-entry
              }}
              onClick={(e) => e.stopPropagation()}
              onContextMenu={(e) => e.stopPropagation()}
              onKeyDown={(e) => {
                if (e.key !== "Escape") return;
                e.preventDefault();
                e.stopPropagation(); // close the submenu only, keep the menu
                const anchor = repoAnchor();
                closeRepoFlyout();
                focusRepoTriggerQuietly(anchor);
              }}
              data-ac-testid={`${testIdPrefix()}.${repoFlyout()?.index ?? 0}.browse.flyout`}
            >
              <For each={repoBrowseItems(repo())}>
                {(item) => (
                  <button
                    class="session-context-option"
                    title={item.url}
                    onClick={[openRepoBrowseItem, item.url]}
                    data-ac-testid={
                      `${testIdPrefix()}.${repoFlyout()?.index ?? 0}.browse.${item.id}`
                    }
                    data-ac-role="menuitem"
                  >
                    {item.label}
                  </button>
                )}
              </For>
            </div>
          )}
        </Show>
      </Portal>
    );
  };

  const renderRepoMenuEntries = (repos: () => SessionRepo[], testIdPrefix: () => string) => (
    <>
      <Show when={repos().length > 0}>
        <For each={repos()}>
          {(repo, index) => {
            const browseItems = () => repoBrowseItems(repo);
            return (
              <button
                class="session-context-option session-context-repo-option"
                title={repo.sourcePath}
                onClick={() => void openRepoFolder(repo.sourcePath)}
                onMouseEnter={(e) => {
                  if (browseItems().length > 0) {
                    openRepoFlyout(index(), repo, e.currentTarget);
                  } else {
                    closeRepoFlyout();
                  }
                }}
                onMouseLeave={scheduleRepoFlyoutClose}
                onFocus={(e) => {
                  if (repoFocusSuppressed()) return; // Escape refocus, see F.5
                  if (browseItems().length > 0) openRepoFlyout(index(), repo, e.currentTarget);
                }}
                onKeyDown={(e) => {
                  if (e.key === "ArrowRight" && browseItems().length > 0) {
                    e.preventDefault();
                    e.stopPropagation();
                    openRepoFlyout(index(), repo, e.currentTarget);
                    focusFirstRepoFlyoutItem();
                    return;
                  }
                  if (e.key === "Escape" && repoFlyout()) {
                    e.preventDefault();
                    e.stopPropagation(); // close the submenu only, keep the menu
                    closeRepoFlyout();
                  }
                }}
                data-ac-testid={`${testIdPrefix()}.${index()}`}
                data-ac-role="menuitem"
              >
                <span class="session-context-option-icon" aria-hidden="true">
                  <svg class="session-context-repo-icon" viewBox="0 0 16 16" aria-hidden="true">
                    <path
                      fill="currentColor"
                      d={
                        "M1.75 4.25A1.75 1.75 0 0 1 3.5 2.5h3.1c.46 0 .9.18 1.22" +
                        ".5l.9.9h3.78A1.75 1.75 0 0 1 14.25 5.65v5.1a1.75 1.75 0" +
                        " 0 1-1.75 1.75h-9A1.75 1.75 0 0 1 1.75 10.75v-6.5Z"
                      }
                    />
                  </svg>
                </span>
                <span class="session-context-repo-label">{repo.label}</span>
                <Show when={browseItems().length > 0}>
                  <span
                    class="session-context-submenu-arrow"
                    data-ac-testid={`${testIdPrefix()}.${index()}.browse.arrow`}
                  >
                    &rsaquo;
                  </span>
                </Show>
              </button>
            );
          }}
        </For>
      </Show>
      {/* Deliberately OUTSIDE the entry-count <Show>: a transient empty
          list must not unmount the Portal while repoFlyout() is non-null. */}
      {renderRepoBrowseFlyout(repos, testIdPrefix)}
    </>
  );

  return {
    resolveRepoRemotes,
    renderRepoMenuEntries,
  };
}
