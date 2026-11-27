use modules::Context;
use sys::host;

const MIN_HEAP_MB: i64 = 2048;
const MAX_HEAP_MB: i64 = 8192;
const HEAP_DIVISOR: i64 = 2;
const METASPACE_MB: i64 = 1024;
const CODE_CACHE_MB: i64 = 512;
const FALLBACK_TOTAL_KB: i64 = 4 * 1024 * 1024;

pub(super) fn vmoptions(heap: i64) -> String {
    format!(
        "-Xms512m\n-Xmx{heap}m\n-XX:MaxMetaspaceSize={METASPACE_MB}m\n-XX:ReservedCodeCacheSize={CODE_CACHE_MB}m\n-XX:+UseG1GC\n-XX:+HeapDumpOnOutOfMemoryError\n-XX:-OmitStackTraceInFastThrow\n-ea\n-Dsun.io.useCanonPrefixCache=false\n-Djdk.http.auth.tunneling.disabledSchemes=\"\"\n"
    )
}

/// An oversized heap is OOM-killed mid-indexing, so on a small machine the floor bends to three quarters of RAM.
pub(super) fn heap_mb(ctx: &Context) -> i64 {
    let total = host::mem_total_kb(ctx).unwrap_or(FALLBACK_TOTAL_KB) / 1024;
    let heap = total / HEAP_DIVISOR;
    let floor = MIN_HEAP_MB.min(total * 3 / 4);

    if heap < floor {
        return floor;
    }

    heap.min(MAX_HEAP_MB)
}
