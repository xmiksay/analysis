import { onScopeDispose, ref } from "vue";

/**
 * Calls `tick` every `interval` ms while it resolves `true`, for at most `timeout` ms after `start`; then
 * `timedOut` is set. A failed tick counts as "go on". Stops when the calling component unmounts.
 */
export function usePolling(tick: () => Promise<boolean>, { interval = 3000, timeout = 120_000 } = {}) {
  const active = ref(false);
  const timedOut = ref(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let deadline = 0;
  let run = 0;

  function stop(): void {
    clearTimeout(timer);
    timer = undefined;
    active.value = false;
    run++;
  }

  function schedule(mine: number): void {
    timer = setTimeout(async () => {
      const goOn = await tick().catch(() => true);
      if (mine !== run) return;
      if (!goOn) stop();
      else if (Date.now() + interval > deadline) {
        stop();
        timedOut.value = true;
      } else schedule(mine);
    }, interval);
  }

  function start(): void {
    stop();
    timedOut.value = false;
    active.value = true;
    deadline = Date.now() + timeout;
    schedule(run);
  }

  onScopeDispose(stop);
  return { active, timedOut, start, stop };
}
