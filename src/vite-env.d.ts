/// <reference types="vite/client" />
interface ImportMetaEnv {
  readonly VITE_BACKEND?: "bridge" | "mock";
  readonly VITE_BRIDGE_URL?: string;
}
