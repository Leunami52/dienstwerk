// Typed access to the commands of the Rust side (types generated from Rust by ts-rs, see src/lib/generated).
import { invoke } from "@tauri-apps/api/core";
import type { ApiError } from "./generated/ApiError";
import type { AppInfo } from "./generated/AppInfo";
import type { DatasetInfo } from "./generated/DatasetInfo";
import type { Catalog } from "./generated/Catalog";
import type { PayerFormDto } from "./generated/PayerFormDto";
import type { PayerItem } from "./generated/PayerItem";
import type { VenueFormDto } from "./generated/VenueFormDto";
import type { VenueItem } from "./generated/VenueItem";
import type { Choice } from "./generated/Choice";
import type { EntryContext } from "./generated/EntryContext";
import type { LimitDialog } from "./generated/LimitDialog";
import type { LimitService } from "./generated/LimitService";
import type { Note } from "./generated/Note";
import type { PaidToday } from "./generated/PaidToday";
import type { SaveResult } from "./generated/SaveResult";
import type { ServiceDetail } from "./generated/ServiceDetail";
import type { ServiceFilter } from "./generated/ServiceFilter";
import type { ServiceFormDto } from "./generated/ServiceFormDto";
import type { ServiceList } from "./generated/ServiceList";
import type { ServiceRow } from "./generated/ServiceRow";
import type { TrashRow } from "./generated/TrashRow";
import type { VenueOption } from "./generated/VenueOption";
import type { FolderState } from "./generated/FolderState";
import type { ImportReport } from "./generated/ImportReport";
import type { ProfileForm } from "./generated/ProfileForm";
import type { ProfileSaved } from "./generated/ProfileSaved";
import type { Status } from "./generated/Status";
import type { WizardInfo } from "./generated/WizardInfo";

export type {
  Choice, EntryContext, LimitDialog, LimitService, Note, PaidToday, SaveResult, ServiceDetail, ServiceFilter,
  ServiceFormDto, ServiceList, ServiceRow, TrashRow, VenueOption,
};
export type { Catalog, PayerFormDto, PayerItem, VenueFormDto, VenueItem };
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
  entryContext: (venueId: string | null = null, date: string | null = null) =>
    invoke<EntryContext>("entry_context", { venueId, date }),
  listServices: (filter: ServiceFilter) => invoke<ServiceList>("list_services", { filter }),
  checkService: (form: ServiceFormDto, serviceId: string | null) =>
    invoke<string[]>("check_service", { form, serviceId }),
  saveService: (form: ServiceFormDto, serviceId: string | null, action: string | null = null) =>
    invoke<SaveResult>("save_service", { form, serviceId, action }),
  getService: (id: string) => invoke<ServiceDetail>("get_service", { id }),
  deleteService: (id: string) => invoke<Note>("delete_service", { id }),
  restoreService: (id: string) => invoke<Note>("restore_service", { id }),
  listTrash: () => invoke<TrashRow[]>("list_trash"),
  markPaidToday: (id: string) => invoke<PaidToday>("mark_paid_today", { id }),
  deletePayment: (paymentId: string) => invoke<Note>("delete_payment", { paymentId }),
  getCatalog: () => invoke<Catalog>("get_catalog"),
  saveVenue: (form: VenueFormDto, id: string | null) => invoke<Note[]>("save_venue", { form, id }),
  deleteVenue: (id: string) => invoke<Note>("delete_venue", { id }),
  savePayer: (form: PayerFormDto, id: string | null) => invoke<Note>("save_payer", { form, id }),
  deletePayer: (id: string) => invoke<Note>("delete_payer", { id }),
  importCsv: (args: { services: string; venues: string | null; autoVenues: boolean; run: boolean }) =>
    invoke<ImportReport>("import_csv_files", args),
};
