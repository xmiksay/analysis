import { useRouter } from "vue-router";

/**
 * A click handler for rendered content (markdown, inserted SVG drawings): its app links (`a[data-internal]`)
 * navigate in the SPA; modified clicks (new tab, …) stay the browser's.
 */
export function useInternalLinks(): (event: MouseEvent) => void {
  const router = useRouter();
  return (event) => {
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
      return;
    }
    const link = (event.target as Element | null)?.closest?.("a[data-internal]");
    const href = link?.getAttribute("href") ?? link?.getAttributeNS("http://www.w3.org/1999/xlink", "href");
    if (!href) return;
    event.preventDefault();
    void router.push(href);
  };
}
