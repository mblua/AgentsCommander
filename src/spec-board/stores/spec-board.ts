
import { createStore } from "solid-js/store";
import { SpecBoardConflict, SpecBoardSnapshot } from "../../shared/types";

export interface SpecBoardState {
  docId: string | null;
  repoRoot: string | null;
  path: string | null;
  content: string;
  dirty: boolean;
  conflict: SpecBoardConflict | null;
  actionError: string | null;
  snapshots: SpecBoardSnapshot[];
  versionIndex: number;
  versionCount: number;
  lastExternalUpdateAt: number | null;
  showAskAgent: boolean;
}

export const [specBoardStore, setSpecBoardStore] = createStore<SpecBoardState>({
  docId: null,
  repoRoot: null,
  path: null,
  content: "",
  dirty: false,
  conflict: null,
  actionError: null,
  snapshots: [],
  versionIndex: 0,
  versionCount: 0,
  lastExternalUpdateAt: null,
  showAskAgent: false,
});
