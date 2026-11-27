// Which page the window shows (no URLs needed in a desktop app – just the current page).
export type Page = "home" | "datasets";

export const route = $state<{ page: Page }>({ page: "home" });

export function navigate(page: Page): void {
  route.page = page;
  window.scrollTo(0, 0);
}
