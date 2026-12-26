import { Component } from "solid-js";
import { SpecBoardAPI } from "../../shared/ipc";
import { specBoardStore, setSpecBoardStore } from "../stores/spec-board";

const SpecBoardToolbar: Component = () => {
  const handleNew = async () => {
    try {
      const oldDocId = specBoardStore.docId;
      const doc = await SpecBoardAPI.new(specBoardStore.repoRoot);
      if (doc) {
        setSpecBoardStore(doc);
        if (oldDocId && oldDocId !== doc.docId) {
          try {
            await SpecBoardAPI.close(oldDocId);
          } catch(err) {
            console.error("Failed to close old doc", err);
          }
        }
      }
    } catch (e) {
      console.error(e);
    }
  };

  const handleOpen = async () => {
    try {
      const oldDocId = specBoardStore.docId;
      const doc = await SpecBoardAPI.pickOpen(specBoardStore.repoRoot);
      if (doc) {
        setSpecBoardStore(doc);
        if (oldDocId && oldDocId !== doc.docId) {
          try {
            await SpecBoardAPI.close(oldDocId);
          } catch(err) {
            console.error("Failed to close old doc", err);
          }
        }
      }
    } catch (e) {
      console.error(e);
      setSpecBoardStore("actionError", String(e));
    }
  };

  const handleSave = async () => {
    if (!specBoardStore.docId) return;
    try {
      if (specBoardStore.path) {
        const doc = await SpecBoardAPI.save(specBoardStore.docId, specBoardStore.content);
        if (doc) setSpecBoardStore(doc);
      } else {
        const doc = await SpecBoardAPI.pickSave(specBoardStore.docId, specBoardStore.content, specBoardStore.repoRoot);
        if (doc) setSpecBoardStore(doc);
      }
    } catch (e) {
      console.error(e);
      setSpecBoardStore("actionError", String(e));
    }
  };

  const handleSaveAs = async () => {
    if (!specBoardStore.docId) return;
    try {
      const doc = await SpecBoardAPI.pickSave(specBoardStore.docId, specBoardStore.content, specBoardStore.repoRoot);
      if (doc) setSpecBoardStore({ ...doc, actionError: null });
    } catch (e) {
      console.error(e);
      setSpecBoardStore("actionError", String(e));
    }
  };

  const toggleAskAgent = () => {
    setSpecBoardStore("showAskAgent", !specBoardStore.showAskAgent);
  };

  const canAskAgent = () => specBoardStore.path !== null;

  return (
    <div class="spec-board-toolbar">
      <button onClick={handleNew}>New</button>
      <button onClick={handleOpen}>Open</button>
      <button onClick={handleSave} disabled={!specBoardStore.dirty && !!specBoardStore.path}>Save</button>
      <button onClick={handleSaveAs}>Save As</button>
      <button onClick={toggleAskAgent} disabled={!canAskAgent()}>Ask Agent</button>
    </div>
  );
};

export default SpecBoardToolbar;
