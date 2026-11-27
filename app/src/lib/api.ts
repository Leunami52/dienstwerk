// Typed access to the commands of the Rust side (types generated from Rust by ts-rs, see src/lib/generated).
import { invoke } from "@tauri-apps/api/core";
import type { ApiError } from "./generated/ApiError";
import type { AppInfo } from "./generated/AppInfo";
import type { DatasetInfo } from "./generated/DatasetInfo";
import type { FolderState } from "./generated/FolderState";
import type { ImportReport } from "./generated/ImportReport";
import type { ProfileForm } from "./generated/ProfileForm";
import type { ProfileSaved } from "./generated/ProfileSaved";
import type { Status } from "./generated/Status";
import type { WizardInfo } from "./generated/WizardInfo";

export type { AppInfo, DatasetInfo, FolderState, ImportReport, ProfileForm, ProfileSaved, Status, WizardInfo };

/** The error of a failed command (German message, optional code and field errors). */
export function apiError(error: unknown): ApiError {
  if (typeof error === "object" && error !== null && "message" in error) {
    const e = error as Partial<ApiError>;
    return { message: String(e.message), code: e.code ?? null, fields: e.fields ?? {} };
  }
  return { message: messageOf(error), code: null, fields: {} };
}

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
  wizardInfo: () => invoke<WizardInfo>("wizard_info"),
  inspectFolder: (path: string) => invoke<FolderState>("inspect_folder", { path }),
  setupDataSet: (args: { path: string; isNew: boolean; deviceName: string; replaceLocal: boolean }) =>
    invoke<Status>("setup_data_set", {
      path: args.path,
      new: args.isNew,
      deviceName: args.deviceName,
      replaceLocal: args.replaceLocal,
    }),
  getProfile: () => invoke<ProfileForm>("get_profile"),
  saveProfile: (form: ProfileForm) => invoke<ProfileSaved>("save_profile", { form }),
  listDatasets: () => invoke<DatasetInfo[]>("list_datasets"),
  switchDataset: (key: string) => invoke<Status>("switch_dataset", { key }),
  addDataset: (args: { path: string; isNew: boolean; label: string; test: boolean; replaceLocal: boolean }) =>
    invoke<Status>("add_dataset", {
      path: args.path,
      new: args.isNew,
      label: args.label,
      test: args.test,
      replaceLocal: args.replaceLocal,
    }),
  updateDataset: (key: string, label: string, test: boolean) => invoke<Status>("update_dataset", { key, label, test }),
  removeDataset: (key: string) => invoke<DatasetInfo[]>("remove_dataset", { key }),
  importCsv: (args: { services: string; venues: string | null; autoVenues: boolean; run: boolean }) =>
    invoke<ImportReport>("import_csv_files", args),
};
