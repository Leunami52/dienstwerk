// Typed access to the commands of the Rust side (types generated from Rust by ts-rs, see src/lib/generated).
import { invoke } from "@tauri-apps/api/core";
import type { ApiError } from "./generated/ApiError";
import type { AppInfo } from "./generated/AppInfo";
import type { UndoState } from "./generated/UndoState";
import type { DatasetInfo } from "./generated/DatasetInfo";
import type { RequestRow } from "./generated/RequestRow";
import type { RequestList } from "./generated/RequestList";
import type { RequestItem } from "./generated/RequestItem";
import type { RequestDetail } from "./generated/RequestDetail";
import type { SelectionQuery } from "./generated/SelectionQuery";
import type { SelectionGroup } from "./generated/SelectionGroup";
import type { BlockedService } from "./generated/BlockedService";
import type { FormOptionsDto } from "./generated/FormOptionsDto";
import type { Selection } from "./generated/Selection";
import type { NewRequests } from "./generated/NewRequests";
import type { PreviewForm } from "./generated/PreviewForm";
import type { Preview } from "./generated/Preview";
import type { CreatedForm } from "./generated/CreatedForm";
import type { PaymentRow } from "./generated/PaymentRow";
import type { PaymentList } from "./generated/PaymentList";
import type { CandidateGroup } from "./generated/CandidateGroup";
import type { NewPaymentContext } from "./generated/NewPaymentContext";
import type { PaymentForm } from "./generated/PaymentForm";
import type { PaymentDetail } from "./generated/PaymentDetail";
import type { AddFilter } from "./generated/AddFilter";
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
import type { PaidRequest } from "./generated/PaidRequest";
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
import type { LegacyInfo } from "./generated/LegacyInfo";
import type { TemplateInfo } from "./generated/TemplateInfo";
import type { TemplateList } from "./generated/TemplateList";
import type { MailDraft } from "./generated/MailDraft";
import type { MailSettings } from "./generated/MailSettings";
import type { SubjectPreset } from "./generated/SubjectPreset";
import type { QuarterInfo } from "./generated/QuarterInfo";
import type { QuarterReminder } from "./generated/QuarterReminder";
import type { Overview } from "./generated/Overview";
import type { SumsDto } from "./generated/SumsDto";
import type { MonthDto } from "./generated/MonthDto";
import type { YearDto } from "./generated/YearDto";
import type { NamedSums } from "./generated/NamedSums";
import type { LimitIssue } from "./generated/LimitIssue";
import type { Mismatch } from "./generated/Mismatch";
import type { OverlapDto } from "./generated/OverlapDto";
import type { SettingsView } from "./generated/SettingsView";
import type { SettingsForm } from "./generated/SettingsForm";
import type { FileNameSetting } from "./generated/FileNameSetting";
import type { SyncInfo } from "./generated/SyncInfo";
import type { MergeLog } from "./generated/MergeLog";
import type { CheckoutList } from "./generated/CheckoutList";
import type { CheckoutRow } from "./generated/CheckoutRow";
import type { CheckoutCreated } from "./generated/CheckoutCreated";
import type { CheckoutDetail } from "./generated/CheckoutDetail";
import type { CheckoutItem } from "./generated/CheckoutItem";
import type { RestoreInput } from "./generated/RestoreInput";
import type { RestoreCheck } from "./generated/RestoreCheck";

export type {
  Choice, EntryContext, LimitDialog, LimitService, Note, PaidToday, SaveResult, ServiceDetail, ServiceFilter,
  ServiceFormDto, ServiceList, ServiceRow, TrashRow, VenueOption,
};
export type {
  RequestRow, RequestList, RequestItem, RequestDetail, SelectionQuery, SelectionGroup, BlockedService, FormOptionsDto, Selection, NewRequests, PreviewForm, Preview, CreatedForm, PaymentRow, PaymentList, CandidateGroup, NewPaymentContext, PaymentForm, PaymentDetail, AddFilter,
};
export type {
  QuarterInfo, QuarterReminder, Overview, SumsDto, MonthDto, YearDto, NamedSums, LimitIssue, Mismatch, OverlapDto, SettingsView, SettingsForm, FileNameSetting, SyncInfo, MergeLog, CheckoutList, CheckoutRow, CheckoutCreated, CheckoutDetail, CheckoutItem, RestoreInput, RestoreCheck,
};
export type { MailDraft, MailSettings, SubjectPreset };
export type { TemplateInfo, TemplateList };
export type { LegacyInfo };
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
  deleteServices: (ids: string[]) => invoke<Note>("delete_services", { ids }),
  restoreServices: (ids: string[]) => invoke<Note>("restore_services", { ids }),
  acknowledgeArrived: () => invoke<void>("acknowledge_arrived"),
  undoState: () => invoke<UndoState>("undo_state"),
  exportServicesCsv: (filter: ServiceFilter, path: string) => invoke<Note>("export_services_csv", { filter, path }),
  saveSeries: (form: ServiceFormDto, until: string, weeks: number) => invoke<Note[]>("save_series", { form, until, weeks }),
  getUpdateCheck: () => invoke<boolean>("get_update_check"),
  setUpdateCheck: (on: boolean) => invoke<boolean>("set_update_check", { on }),
  undo: () => invoke<Note>("undo"),
  redo: () => invoke<Note>("redo"),
  listTrash: () => invoke<TrashRow[]>("list_trash"),
  markPaidToday: (id: string) => invoke<PaidToday>("mark_paid_today", { id }),
  deletePayment: (paymentId: string) => invoke<Note>("delete_payment", { paymentId }),
  getCatalog: () => invoke<Catalog>("get_catalog"),
  saveVenue: (form: VenueFormDto, id: string | null) => invoke<Note[]>("save_venue", { form, id }),
  deleteVenue: (id: string) => invoke<Note>("delete_venue", { id }),
  savePayer: (form: PayerFormDto, id: string | null) => invoke<Note>("save_payer", { form, id }),
  deletePayer: (id: string) => invoke<Note>("delete_payer", { id }),
  listRequests: (status: string) => invoke<RequestList>("list_requests", { status }),
  requestDetail: (id: string) => invoke<RequestDetail>("request_detail", { id }),
  submitRequest: (id: string, date: string) => invoke<Note>("submit_request", { id, date }),
  unsubmitRequest: (id: string) => invoke<Note>("unsubmit_request", { id }),
  voidRequest: (id: string) => invoke<Note>("void_request", { id }),
  regenerateRequest: (id: string) => invoke<Note>("regenerate_request", { id }),
  requestSelection: (query: SelectionQuery) => invoke<Selection>("request_selection", { query }),
  requestPreview: (req: NewRequests) => invoke<Preview>("request_preview", { req }),
  generateRequests: (req: NewRequests) => invoke<CreatedForm[]>("generate_requests", { req }),
  markManual: (req: NewRequests) => invoke<Note>("mark_manual", { req }),
  resolveDayLimit: (date: string, payerId: string | null, action: string) =>
    invoke<Note>("resolve_day_limit", { date, payerId, action }),
  listPayments: () => invoke<PaymentList>("list_payments"),
  paymentCandidates: (includeOpen: boolean, payerId: string) =>
    invoke<NewPaymentContext>("payment_candidates", { includeOpen, payerId }),
  payRequest: (id: string, receivedOn: string) => invoke<PaidRequest>("pay_request", { id, receivedOn }),
  createPayment: (serviceIds: string[], form: PaymentForm) => invoke<Note[]>("create_payment", { serviceIds, form }),
  paymentDetail: (id: string, filter: AddFilter) => invoke<PaymentDetail>("payment_detail", { id, filter }),
  updatePayment: (id: string, form: PaymentForm) => invoke<Note[]>("update_payment", { id, form }),
  addToPayment: (id: string, serviceIds: string[], allowMove: boolean) =>
    invoke<Note[]>("add_to_payment", { id, serviceIds, allowMove }),
  matchPaymentAmount: (id: string) => invoke<Note>("match_payment_amount", { id }),
  unlinkFromPayment: (id: string, serviceId: string) => invoke<Note>("unlink_from_payment", { id, serviceId }),
  importCsv: (args: { services: string; venues: string | null; autoVenues: boolean; run: boolean }) =>
    invoke<ImportReport>("import_csv_files", args),
  overview: (year: string) => invoke<Overview>("overview", { year }),
  getSettings: () => invoke<SettingsView>("get_settings"),
  saveSettings: (form: SettingsForm) => invoke<Note>("save_settings", { form }),
  syncInfo: () => invoke<SyncInfo>("sync_info"),
  acknowledgeMerges: () => invoke<Note>("acknowledge_merges"),
  autoSync: () => invoke<boolean>("auto_sync"),
  listCheckouts: () => invoke<CheckoutList>("list_checkouts"),
  createCheckout: (kind: string, sourceIds: string[]) => invoke<CheckoutCreated>("create_checkout", { kind, sourceIds }),
  checkoutDetail: (id: string) => invoke<CheckoutDetail>("checkout_detail", { id }),
  restoreCheck: (input: RestoreInput) => invoke<RestoreCheck>("restore_check", { input }),
  restoreApply: (input: RestoreInput, overwrite: boolean) => invoke<Note>("restore_apply", { input, overwrite }),
  saveCsvTemplate: (kind: string, path: string) => invoke<Note>("save_csv_template", { kind, path }),
  licenseText: () => invoke<string>("license_text"),
  guidePath: () => invoke<string | null>("guide_path"),
  mailDraft: (requestIds: string[]) => invoke<MailDraft>("mail_draft", { requestIds }),
  templateStatus: () => invoke<TemplateList>("template_status"),
  importTemplates: (paths: string[]) => invoke<Note[]>("import_templates", { paths }),
  removeLegacyLauncher: () => invoke<Note>("remove_legacy_launcher"),
  dismissLegacyHint: () => invoke<void>("dismiss_legacy_hint"),
};
