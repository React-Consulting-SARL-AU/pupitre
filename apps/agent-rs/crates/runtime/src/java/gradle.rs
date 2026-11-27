use modules::Context;
use sys::host;

pub(super) const MIN_HEAP_MB: i64 = 1024;
pub(super) const MAX_HEAP_MB: i64 = 4096;
const METASPACE_MB: i64 = 512;
const HEAP_DIVISOR: i64 = 2;
const FALLBACK_RAM_KB: i64 = 2 * 1024 * 1024;

pub(super) fn gradle_properties(heap: i64) -> String {
    format!(
        "org.gradle.daemon=true\norg.gradle.parallel=true\norg.gradle.caching=true\norg.gradle.jvmargs=-Xmx{heap}m -XX:MaxMetaspaceSize={METASPACE_MB}m\n"
    )
}

/// A daemon above the machine's RAM gets killed by the memory guard mid-build, which reads as a compiler error.
pub(super) fn heap_mb(ctx: &Context) -> i64 {
    let total_kb = host::mem_total_kb(ctx).unwrap_or(FALLBACK_RAM_KB);

    (total_kb / 1024 / HEAP_DIVISOR).clamp(MIN_HEAP_MB, MAX_HEAP_MB)
}
