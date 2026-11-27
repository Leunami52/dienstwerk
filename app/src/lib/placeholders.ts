// Filling in `{placeholder}`s for live examples (the same rules as the Rust side: unknown ones stay as typed).
export function fill(pattern: string, values: readonly (readonly [string, string])[]): string {
  const map = new Map(values);
  return pattern.replace(/\{([^{}]*)\}/g, (whole, name: string) => map.get(name) ?? whole);
}
