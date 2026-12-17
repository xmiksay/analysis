/** Full-page navigation (another host or a fresh boot); its own module so tests can mock it. */
export function goTo(url: string): void {
  window.location.assign(url);
}
