// The app's own context menus everywhere (contract v5 §19.27.5, features/app/context_menus.feature).
// One host renders `uiStore.contextMenu`; the asset menu keeps its own host (AssetContextMenu).
// `installContextMenuRule` cancels the web page's menu on every right-click that no surface
// handled: editable fields get a text menu, selected text a Copy item, and in dev builds Shift
// keeps the browser's menu for Inspect.
import { ClipboardPaste, Copy, Scissors, TextSelect } from "lucide-react";
import { useMemo } from "react";
import { useUi } from "../stores/uiStore";
import { Menu, type MenuEntry } from "./Menu";

export function ContextMenuHost() {
  const m = useUi((s) => s.contextMenu);
  const close = useUi((s) => s.closeContextMenu);
  const at = useMemo(() => (m ? { x: m.x, y: m.y } : null), [m]);
  if (!m || !at) return null;
  return <Menu at={at} items={m.items as MenuEntry[]} onClose={close} minWidth={m.minWidth ?? 232} label={m.label} />;
}

/** Open a menu at a mouse event (cancels the web page's menu). */
export function openMenuAt(e: { preventDefault(): void; stopPropagation?(): void; clientX: number; clientY: number }, label: string, items: MenuEntry[], minWidth?: number): void {
  e.preventDefault();
  e.stopPropagation?.();
  useUi.getState().openContextMenu({ x: e.clientX, y: e.clientY, label, items, minWidth });
}

/** Open a menu below an element (keyboard: Shift+F10, the Menu key, a ⋯ button). */
export function openMenuAtElement(el: Element, label: string, items: MenuEntry[], minWidth?: number): void {
  const r = el.getBoundingClientRect();
  useUi.getState().openContextMenu({ x: Math.round(r.left + Math.min(24, r.width / 2)), y: Math.round(r.bottom), label, items, minWidth });
}

/** The keys that open an element's menu from the keyboard. */
export function isMenuKey(e: { key: string; shiftKey: boolean }): boolean {
  return (e.shiftKey && e.key === "F10") || e.key === "ContextMenu";
}

type Editable = HTMLInputElement | HTMLTextAreaElement | HTMLElement;

const TEXT_INPUT = /^(text|search|url|email|password|tel|number)$/i;

function editableOf(t: EventTarget | null): Editable | null {
  if (!(t instanceof Element)) return null;
  const el = t.closest("input, textarea, [contenteditable=''], [contenteditable='true']");
  if (!el) return null;
  if (el instanceof HTMLInputElement && !TEXT_INPUT.test(el.type || "text")) return null;
  return el as Editable;
}

function hasSelection(el: Editable): boolean {
  if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
    try {
      return (el.selectionStart ?? 0) !== (el.selectionEnd ?? 0);
    } catch {
      return false;
    }
  }
  return !(window.getSelection()?.isCollapsed ?? true);
}

function readOnly(el: Editable): boolean {
  if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) return el.readOnly || el.disabled;
  return false;
}

/** Cut, Copy, Paste, Select all for a text field (§19.27.5). */
export function textMenuItems(el: Editable): MenuEntry[] {
  const sel = hasSelection(el);
  const ro = readOnly(el);
  const focus = () => el.focus({ preventScroll: true });
  return [
    { id: "cut", label: "Cut", icon: <Scissors size={15} />, shortcut: "Ctrl+X", disabled: !sel || ro, onSelect: () => (focus(), document.execCommand("cut")) },
    { id: "copy", label: "Copy", icon: <Copy size={15} />, shortcut: "Ctrl+C", disabled: !sel, onSelect: () => (focus(), document.execCommand("copy")) },
    {
      id: "paste",
      label: "Paste",
      icon: <ClipboardPaste size={15} />,
      shortcut: "Ctrl+V",
      disabled: ro,
      onSelect: () => {
        focus();
        // insertText keeps the field's undo history and fires the input event React listens to.
        void navigator.clipboard
          ?.readText()
          .then((t) => t && document.execCommand("insertText", false, t))
          .catch(() => document.execCommand("paste"));
      },
    },
    { type: "separator", id: "s" },
    {
      id: "all",
      label: "Select all",
      icon: <TextSelect size={15} />,
      shortcut: "Ctrl+A",
      onSelect: () => {
        focus();
        if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) el.select();
        else document.execCommand("selectAll");
      },
    },
  ];
}

/** Install the global rule; returns the uninstaller. `dev` keeps Shift+right-click for Inspect. */
export function installContextMenuRule(dev: boolean): () => void {
  const onContext = (e: MouseEvent) => {
    if (e.defaultPrevented) return; // a surface opened its own menu
    if (dev && e.shiftKey) return; // the browser's menu (Inspect) in dev builds
    e.preventDefault();
    const el = editableOf(e.target);
    if (el) {
      useUi.getState().openContextMenu({ x: e.clientX, y: e.clientY, label: "Text", items: textMenuItems(el), minWidth: 200 });
      return;
    }
    const text = window.getSelection()?.toString() ?? "";
    if (text.trim()) {
      const items: MenuEntry[] = [{ id: "copy", label: "Copy", icon: <Copy size={15} />, shortcut: "Ctrl+C", onSelect: () => void navigator.clipboard?.writeText(text).catch(() => document.execCommand("copy")) }];
      useUi.getState().openContextMenu({ x: e.clientX, y: e.clientY, label: "Selected text", items, minWidth: 180 });
    }
    // Anything else: no menu at all.
  };
  document.addEventListener("contextmenu", onContext);
  return () => document.removeEventListener("contextmenu", onContext);
}
