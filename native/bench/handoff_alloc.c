// Diagnostic only. Build with cc -O2 -shared -fPIC on glibc Linux.
// Count allocator calls, including startup. Never use for timings.
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

extern void *__libc_malloc(size_t);
extern void *__libc_calloc(size_t, size_t);
extern void *__libc_realloc(void *, size_t);
static _Atomic unsigned long calls;
void *malloc(size_t n) {
    atomic_fetch_add_explicit(&calls, 1, memory_order_relaxed);
    return __libc_malloc(n);
}
void *calloc(size_t n, size_t size) {
    atomic_fetch_add_explicit(&calls, 1, memory_order_relaxed);
    return __libc_calloc(n, size);
}
void *realloc(void *p, size_t n) {
    atomic_fetch_add_explicit(&calls, 1, memory_order_relaxed);
    return __libc_realloc(p, n);
}
__attribute__((destructor)) static void report(void) {
    fprintf(stderr, "pid=%d alloc_calls=%lu\n", getpid(), atomic_load(&calls));
}
