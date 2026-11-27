// Typed access to the commands of the Rust side (types generated from Rust by ts-rs, see src/lib/generated).
import { invoke } from "@tauri-apps/api/core";
import type { ApiError } from "./generated/ApiError";
import type { AppInfo } from "./generated/AppInfo";
import type { Status } from "./generated/Status";

export type { AppInfo, Status };

/** The message of a failed command (or of any other error), for showing to the user. */
export function messageOf(error: unknown): string {
  if (typeof error === "object" && error !== null && "message" in error) {
    return String((error as ApiError).message);
  }
  return String(error);
}

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  status: () => invoke<Status>("status"),
  syncNow: () => invoke<Status>("sync_now"),
};
