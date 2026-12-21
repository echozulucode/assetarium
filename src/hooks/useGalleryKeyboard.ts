// Gallery keyboard model (Iconarium's). Active only when menus/dialogs are closed and the user is
// not typing in an input.
import { useEffect, useRef } from "react";
import { copyPaths } from "../app/commands";
import { isTypingTarget } from "../app/focus";
import type { MoveKey } from "../lib/selection";
import { useSelection } from "../stores/selectionStore";
import { useUi } from "../stores/uiStore";
import { useDialogs } from "../app/dialogs";

const MOVE_KEYS: Record<string, MoveKey> = {
  ArrowLeft: "left",
  ArrowRight: "right",
  ArrowUp: "up",
  ArrowDown: "down",
  Home: "home",
  End: "end",
  PageUp: "pageup",
  PageDown: "pagedown",
};

export interface GalleryKeyboardContext {
  columns: number;
  pageRows: number;
  /** Open the context menu for the focused card (Shift+F10 / Menu key). */
  openMenuForFocus(): void;
}

export function gallerySuspended(): boolean {
  const ui = useUi.getState();
  return ui.popovers > 0 || ui.menu !== null;
}

export function useGalleryKeyboard(ctx: GalleryKeyboardContext): void {
  const ref = useRef(ctx);
  ref.current = ctx;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || gallerySuspended() || isTypingTarget(e.target)) return;
      const ctrl = e.ctrlKey || e.metaKey;
      const sel = useSelection.getState();
      const { columns, pageRows } = ref.current;

      const move = MOVE_KEYS[e.key];
      if (move && !e.altKey) {
        e.preventDefault();
        void sel.move(move, columns, pageRows, { shift: e.shiftKey, ctrl: ctrl && !e.shiftKey });
        return;
      }
      if (ctrl && !e.altKey && e.key.toLowerCase() === "a") {
        e.preventDefault();
        void sel.selectAll();
        return;
      }
      if (ctrl && !e.altKey && e.key.toLowerCase() === "c") {
        e.preventDefault();
        void copyPaths(sel.ids());
        return;
      }
      if ((ctrl && e.key === " ") || (e.key === " " && !ctrl && !e.shiftKey)) {
        e.preventDefault();
        sel.toggleFocused();
        return;
      }
      if (e.key === "Escape") {
        if (sel.selected.size > 0) {
          e.preventDefault();
          sel.clear();
        }
        return;
      }
      // Shift+Enter: the full-screen preview of the focused asset (contract v5 §19.27.5).
      if (e.key === "Enter" && e.shiftKey) {
        e.preventDefault();
        const id = sel.primary;
        if (id) useDialogs.getState().openPreview(id);
        return;
      }
      if (e.key === "Enter") {
        e.preventDefault();
        useUi.getState().setDetailOpen(true);
        return;
      }
      if ((e.shiftKey && e.key === "F10") || e.key === "ContextMenu") {
        e.preventDefault();
        ref.current.openMenuForFocus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}
