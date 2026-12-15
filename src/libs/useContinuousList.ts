import { onBeforeUnmount, ref, shallowRef, watch, type ComponentPublicInstance } from "vue";
import { errorMessage } from "./ipc";

type Batch<T> = { items: T[]; offset: number; total: number; hasMore: boolean };

/** Append IPC batches without discarding already visible rows. */
export function useContinuousList<T>(readBatch: (offset: number) => Promise<Batch<T>>) {
  const items = shallowRef<T[]>([]);
  const total = ref(0);
  const loaded = ref(false);
  const loading = ref(false);
  const error = ref("");
  const hasMore = ref(false);
  const sentinel = ref<HTMLElement | null>(null);
  function setSentinel(target: Element | ComponentPublicInstance | null) {
    sentinel.value = target instanceof HTMLElement ? target : null;
  }
  let offset = 0;
  let generation = 0;

  async function load() {
    if (loading.value || (loaded.value && !hasMore.value)) return;
    const request = generation;
    loading.value = true;
    error.value = "";
    try {
      const result = await readBatch(offset);
      if (request !== generation) return;
      items.value = items.value.concat(result.items);
      offset = result.offset + result.items.length;
      total.value = result.total;
      hasMore.value = result.hasMore && result.items.length > 0;
      loaded.value = true;
    } catch (cause) {
      if (request === generation) error.value = errorMessage(cause);
    } finally {
      if (request === generation) loading.value = false;
    }
  }

  function reset() {
    generation++;
    offset = 0;
    items.value = [];
    total.value = 0;
    hasMore.value = false;
    loaded.value = false;
    loading.value = false;
    return load();
  }

  watch([sentinel, loading, hasMore, error], ([target, busy, more, failure], _, onCleanup) => {
    if (!target || busy || !more || failure || typeof IntersectionObserver === "undefined") return;
    let active = true;
    const observer = new IntersectionObserver((entries) => {
      if (active && sentinel.value === target && entries.some((entry) => entry.isIntersecting)) void load();
    }, { rootMargin: "0px 0px 160px 0px" });
    observer.observe(target);
    onCleanup(() => { active = false; observer.disconnect(); });
  }, { flush: "post" });

  onBeforeUnmount(() => { generation++; });
  return { items, total, loaded, loading, error, hasMore, setSentinel, reset, load };
}
