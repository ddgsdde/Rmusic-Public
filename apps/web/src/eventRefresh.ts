const EVENT_REFRESH_DELAY = 220;

export function eventRefresh(run: (signal: AbortSignal, current: () => boolean) => void | Promise<unknown>) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let request: AbortController | undefined;
  let version = 0;
  let started = 0;
  let closed = false;

  function flush() {
    if (closed || timer !== undefined || request || version === started) return;
    const expected = version;
    const controller = new AbortController();
    request = controller;
    started = version;
    const current = () => !closed && !controller.signal.aborted && version === expected;
    void Promise.resolve().then(() => {
      if (current()) return run(controller.signal, current);
    }).catch(() => {}).finally(() => {
      request = undefined;
      flush();
    });
  }

  return {
    schedule() {
      if (closed) return;
      version++;
      clearTimeout(timer);
      timer = setTimeout(() => { timer = undefined; flush(); }, EVENT_REFRESH_DELAY);
    },
    start() {
      version++;
      flush();
    },
    close() {
      closed = true;
      clearTimeout(timer);
      request?.abort();
    },
  };
}
