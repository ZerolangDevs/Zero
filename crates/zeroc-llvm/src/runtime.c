/* zeroc-llvm runtime (C) — dynamic ZVal values + std helpers for the LLVM backend.
 * Compiled together with the generated LLVM IR by clang.
 * Semantics mirror `crates/zeroc-codegen/src/runtime.rs` and std/lowlevel_*.rs.
 */
#define _CRT_SECURE_NO_WARNINGS
#if !defined(_WIN32)
#define _DEFAULT_SOURCE
#endif
#include <ctype.h>
#include <errno.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <windows.h>
#include <direct.h>
#else
#include <unistd.h>
#endif

/* Language used by runtime error messages. The compiler driver passes
 * ZERO_LANG_ZH=0/1 from the resolved i18n locale; manual clang builds fall
 * back to ZERO_LANG / system environment. */
#ifndef ZERO_LANG_ZH
#define ZERO_LANG_ZH -1
#endif

static int zv_lang_zh(void) {
#if ZERO_LANG_ZH >= 0
    return ZERO_LANG_ZH;
#else
    const char *v = getenv("ZERO_LANG");
    if (v && *v) {
        if ((v[0] == 'z' || v[0] == 'Z') && (v[1] == 'h' || v[1] == 'H')) return 1;
        if (v[0] == 'e' || v[0] == 'E' || v[0] == 'C' || v[0] == 'P') return 0;
    }
    v = getenv("LC_ALL");
    if (v && *v) {
        if ((v[0] == 'z' || v[0] == 'Z') && (v[1] == 'h' || v[1] == 'H')) return 1;
        if (v[0] == 'e' || v[0] == 'E' || v[0] == 'C' || v[0] == 'P') return 0;
    }
    v = getenv("LC_MESSAGES");
    if (v && *v) {
        if ((v[0] == 'z' || v[0] == 'Z') && (v[1] == 'h' || v[1] == 'H')) return 1;
        if (v[0] == 'e' || v[0] == 'E' || v[0] == 'C' || v[0] == 'P') return 0;
    }
    v = getenv("LANG");
    if (v && *v) {
        if ((v[0] == 'z' || v[0] == 'Z') && (v[1] == 'h' || v[1] == 'H')) return 1;
        if (v[0] == 'e' || v[0] == 'E' || v[0] == 'C' || v[0] == 'P') return 0;
    }
#ifdef _WIN32
    {
        wchar_t buf[85];
        int n = GetUserDefaultLocaleName(buf, 85);
        if (n > 1) return buf[0] == L'z' && buf[1] == L'h';
    }
#endif
    return 0;
#endif
}

/* With LTO the runtime is linked into the generated module; force-inline the
 * hot helpers so integer ops and truthiness become pure register code. */
#ifdef ZERO_LTO
#define ZERO_HOT __attribute__((always_inline))
#else
#define ZERO_HOT
#endif

#define ZV_NIL 0
#define ZV_INT 1
#define ZV_FLOAT 2
#define ZV_BOOL 3
#define ZV_STR 4
#define ZV_LIST 5

typedef struct ZVal {
    int32_t tag;
    /* Explicit padding keeps the union payload at byte offset 8 on every ABI
     * (the LLVM backend reads the i64 payload with getelementptr +8). */
    int32_t _pad;
    union {
        int64_t i;
        double f;
        int32_t b;
        struct {
            char *p;
            int64_t n;
        } s;
    } u;
} ZVal;

/* First-class lists are mutable handles stored in ZVal.u.i. The handle table
 * keeps the ZVal layout unchanged (tag at offset 0, payload at offset 8), so
 * both the LLVM fast paths and the C runtime share one ABI. */
#define ZV_LIST_MAX ((size_t)1048576)

typedef struct ZList {
    ZVal **items;
    size_t len;
    size_t cap;
} ZList;

static ZList **zv_lists = NULL;
static size_t zv_lists_len = 0;
static size_t zv_lists_cap = 0;

/* ---- allocation ---- */

/* Arena allocator: Zero values are immutable and never freed (no GC yet),
 * so bump allocation from large blocks is much faster than malloc per value. */
typedef struct ZvBlock {
    struct ZvBlock *next;
    size_t used;
    size_t cap;
    unsigned char data[1];
} ZvBlock;

static ZvBlock *zv_block = NULL;

ZERO_HOT static void *zv_malloc(size_t n) {
    const size_t align = sizeof(void *);
    n = (n + align - 1) & ~(align - 1);
    if (n == 0) n = align;
    if (!zv_block || zv_block->used + n > zv_block->cap) {
        size_t cap = n > 65536 ? n : 65536;
        ZvBlock *b = (ZvBlock *)malloc(sizeof(ZvBlock) + cap);
        if (!b) {
            fputs(zv_lang_zh() ? "内存不足\n" : "out of memory\n", stderr);
            exit(1);
        }
        b->next = zv_block;
        b->used = 0;
        b->cap = cap;
        zv_block = b;
    }
    void *p = zv_block->data + zv_block->used;
    zv_block->used += n;
    return p;
}

ZERO_HOT static ZVal *zv_new(int32_t tag) {
    ZVal *v = (ZVal *)zv_malloc(sizeof(ZVal));
    v->tag = tag;
    v->u.i = 0;
    return v;
}

static char *zv_strdup_n(const char *s, int64_t n) {
    if (n < 0) n = 0;
    char *p = (char *)zv_malloc((size_t)n + 1);
    if (n > 0 && s) memcpy(p, s, (size_t)n);
    p[n] = '\0';
    return p;
}

/* ---- constructors (exported to LLVM IR) ---- */

#define ZV_SMALL_MIN (-128)
#define ZV_SMALL_MAX 1023
#define ZV_SMALL_COUNT (ZV_SMALL_MAX - ZV_SMALL_MIN + 1)

static ZVal zv_small_ints[ZV_SMALL_COUNT];
static int zv_small_ready = 0;

static void zv_init_small_ints(void) {
    if (zv_small_ready) return;
    for (int i = 0; i < ZV_SMALL_COUNT; i++) {
        zv_small_ints[i].tag = ZV_INT;
        zv_small_ints[i].u.i = (int64_t)(i + ZV_SMALL_MIN);
    }
    zv_small_ready = 1;
}

ZERO_HOT ZVal *zero_nil(void) {
    static ZVal nil_v = {.tag = ZV_NIL};
    return &nil_v;
}

ZERO_HOT ZVal *zero_int(int64_t n) {
    if (n >= ZV_SMALL_MIN && n <= ZV_SMALL_MAX) {
        zv_init_small_ints();
        return &zv_small_ints[n - ZV_SMALL_MIN];
    }
    ZVal *v = (ZVal *)zv_malloc(sizeof(ZVal));
    v->tag = ZV_INT;
    v->u.i = n;
    return v;
}

ZERO_HOT ZVal *zero_float(double f) {
    ZVal *v = zv_new(ZV_FLOAT);
    v->u.f = f;
    return v;
}

ZERO_HOT ZVal *zero_bool(int32_t b) {
    static ZVal true_v = {.tag = ZV_BOOL, .u.b = 1};
    static ZVal false_v = {.tag = ZV_BOOL, .u.b = 0};
    return b ? &true_v : &false_v;
}

ZVal *zero_str(const char *p, int64_t n) {
    ZVal *v = zv_new(ZV_STR);
    v->u.s.p = zv_strdup_n(p, n);
    v->u.s.n = n < 0 ? 0 : n;
    return v;
}

/* ---- first-class lists + stable Timsort ---- */

static ZList *zv_list_ref_tag(const ZVal *handle, int32_t tag) {
    if (!handle || handle->tag != tag) return NULL;
    int64_t h = handle->u.i;
    if (h < 1 || (uint64_t)h > (uint64_t)zv_lists_len) return NULL;
    return zv_lists[(size_t)h - 1];
}

static int zv_list_ensure(ZList *list, size_t need) {
    if (need > ZV_LIST_MAX) return 0;
    if (need <= list->cap) return 1;
    size_t cap = list->cap ? list->cap : 8;
    while (cap < need) {
        if (cap > ZV_LIST_MAX / 2) {
            cap = ZV_LIST_MAX;
            break;
        }
        cap *= 2;
    }
    if (cap > ZV_LIST_MAX) cap = ZV_LIST_MAX;
    if (cap < need) return 0;
    ZVal **next = (ZVal **)realloc(list->items, cap * sizeof(ZVal *));
    if (!next) return 0;
    memset(next + list->len, 0, (cap - list->len) * sizeof(ZVal *));
    list->items = next;
    list->cap = cap;
    return 1;
}

static ZVal *zv_list_new_tag(int32_t tag) {
    if (zv_lists_len == zv_lists_cap) {
        size_t cap = zv_lists_cap ? zv_lists_cap * 2 : 16;
        ZList **next = (ZList **)realloc(zv_lists, cap * sizeof(ZList *));
        if (!next) return zero_nil();
        zv_lists = next;
        zv_lists_cap = cap;
    }
    ZList *list = (ZList *)calloc(1, sizeof(ZList));
    if (!list) return zero_nil();
    zv_lists[zv_lists_len++] = list;
    ZVal *v = zv_new(tag);
    v->u.i = (int64_t)zv_lists_len;
    return v;
}

static int32_t zv_sort_rank(const ZVal *v) {
    if (!v) return 0;
    switch (v->tag) {
        case ZV_NIL: return 0;
        case ZV_BOOL: return 1;
        case ZV_INT:
        case ZV_FLOAT: return 2;
        case ZV_STR: return 3;
        case ZV_LIST: return 4;
        default: return 5;
    }
}

static int zv_cmp_double(double x, double y) {
    int nx = isnan(x) ? 1 : 0;
    int ny = isnan(y) ? 1 : 0;
    if (nx || ny) return nx == ny ? 0 : (nx ? 1 : -1);
    return x < y ? -1 : (x > y ? 1 : 0);
}

/* Total, stable sort order: nil < bool < numbers < strings < lists. */
static int zv_sort_cmp(const ZVal *a, const ZVal *b) {
    if (!a) a = zero_nil();
    if (!b) b = zero_nil();
    int an = a->tag == ZV_INT || a->tag == ZV_FLOAT;
    int bn = b->tag == ZV_INT || b->tag == ZV_FLOAT;
    if (an && bn) {
        if (a->tag == ZV_INT && b->tag == ZV_INT) {
            return a->u.i < b->u.i ? -1 : (a->u.i > b->u.i ? 1 : 0);
        }
        double x = a->tag == ZV_FLOAT ? a->u.f : (double)a->u.i;
        double y = b->tag == ZV_FLOAT ? b->u.f : (double)b->u.i;
        return zv_cmp_double(x, y);
    }
    int32_t ar = zv_sort_rank(a);
    int32_t br = zv_sort_rank(b);
    if (ar != br) return ar < br ? -1 : 1;
    if (a->tag != b->tag) return a->tag < b->tag ? -1 : 1;
    switch (a->tag) {
        case ZV_NIL:
            return 0;
        case ZV_BOOL:
            return (a->u.b > 0 ? 1 : 0) - (b->u.b > 0 ? 1 : 0);
        case ZV_STR: {
            int64_t n = a->u.s.n < b->u.s.n ? a->u.s.n : b->u.s.n;
            int c = memcmp(a->u.s.p, b->u.s.p, (size_t)n);
            if (c == 0) c = (a->u.s.n > b->u.s.n) - (a->u.s.n < b->u.s.n);
            return c < 0 ? -1 : (c > 0 ? 1 : 0);
        }
        case ZV_LIST:
            /* Lists compare by identity; treating them equal keeps sort stable
             * without recursively walking potentially cyclic values. */
            return 0;
        default:
            return 0;
    }
}

#define ZV_TIM_MINRUN 64
#define ZV_TIM_STACK_MAX 128

typedef struct {
    size_t base;
    size_t len;
} ZRun;

static size_t zv_min_run(size_t n) {
    size_t r = 0;
    while (n >= ZV_TIM_MINRUN) {
        r |= n & 1u;
        n >>= 1;
    }
    return n + r;
}

static void zv_reverse_items(ZVal **a, size_t lo, size_t hi) {
    while (lo + 1 < hi) {
        hi--;
        ZVal *tmp = a[lo];
        a[lo] = a[hi];
        a[hi] = tmp;
        lo++;
    }
}

static void zv_binary_insertion(ZVal **a, size_t lo, size_t start, size_t hi) {
    for (size_t i = start; i < hi; i++) {
        if (zv_sort_cmp(a[i - 1], a[i]) <= 0) continue;
        ZVal *pivot = a[i];
        size_t left = lo, right = i;
        while (left < right) {
            size_t mid = left + (right - left) / 2;
            if (zv_sort_cmp(a[mid], pivot) <= 0) left = mid + 1;
            else right = mid;
        }
        memmove(&a[left + 1], &a[left], (i - left) * sizeof(ZVal *));
        a[left] = pivot;
    }
}

static void zv_merge_runs(ZVal **a, size_t base, size_t left, size_t right) {
    if (left == 0 || right == 0) return;
    size_t mid = base + left;
    size_t end = mid + right;
    if (zv_sort_cmp(a[mid - 1], a[mid]) <= 0) return;
    ZVal **tmp = (ZVal **)malloc(left * sizeof(ZVal *));
    if (!tmp) {
        /* OOM fallback: stable insertion merge, never crashes. */
        for (size_t j = mid; j < end; j++) {
            ZVal *v = a[j];
            size_t i = j;
            while (i > base && zv_sort_cmp(a[i - 1], v) > 0) {
                a[i] = a[i - 1];
                i--;
            }
            a[i] = v;
        }
        return;
    }
    memcpy(tmp, a + base, left * sizeof(ZVal *));
    size_t i = 0, j = mid, k = base;
    while (i < left && j < end) {
        if (zv_sort_cmp(tmp[i], a[j]) <= 0) {
            a[k++] = tmp[i++];
        } else {
            a[k++] = a[j++];
        }
    }
    while (i < left) a[k++] = tmp[i++];
    free(tmp);
}

static void zv_merge_at(ZVal **a, ZRun *stack, int *sp, int k) {
    size_t left = stack[k].len;
    size_t right = stack[k + 1].len;
    zv_merge_runs(a, stack[k].base, left, right);
    stack[k].len = left + right;
    for (int i = k + 1; i + 1 < *sp; i++) stack[i] = stack[i + 1];
    (*sp)--;
}

static void zv_timsort(ZVal **a, size_t n) {
    if (!a || n < 2) return;
    size_t minrun = zv_min_run(n);
    ZRun stack[ZV_TIM_STACK_MAX];
    int sp = 0;
    size_t lo = 0;
    while (lo < n) {
        size_t run_hi = lo + 1;
        if (run_hi < n) {
            if (zv_sort_cmp(a[lo], a[lo + 1]) < 0) {
                while (run_hi < n && zv_sort_cmp(a[run_hi - 1], a[run_hi]) <= 0) run_hi++;
            } else {
                while (run_hi < n && zv_sort_cmp(a[run_hi - 1], a[run_hi]) > 0) run_hi++;
                zv_reverse_items(a, lo, run_hi);
            }
        }
        size_t end = run_hi;
        if (end - lo < minrun) {
            size_t force = lo + minrun;
            if (force < lo || force > n) force = n;
            zv_binary_insertion(a, lo, run_hi, force);
            end = force;
        }
        while (sp >= ZV_TIM_STACK_MAX) {
            /* Cannot happen for lists within ZV_LIST_MAX, but stay safe. */
            zv_merge_at(a, stack, &sp, sp - 2);
        }
        stack[sp].base = lo;
        stack[sp].len = end - lo;
        sp++;
        while (sp > 1) {
            if (sp >= 3 && stack[sp - 3].len <= stack[sp - 2].len + stack[sp - 1].len) {
                if (stack[sp - 3].len < stack[sp - 1].len) {
                    zv_merge_at(a, stack, &sp, sp - 3);
                } else {
                    zv_merge_at(a, stack, &sp, sp - 2);
                }
            } else if (stack[sp - 2].len <= stack[sp - 1].len) {
                zv_merge_at(a, stack, &sp, sp - 2);
            } else {
                break;
            }
        }
        lo = end;
    }
    while (sp > 1) {
        int k = (sp >= 3 && stack[sp - 3].len < stack[sp - 1].len) ? sp - 3 : sp - 2;
        zv_merge_at(a, stack, &sp, k);
    }
}

static int zv_list_index(const ZVal *idx, size_t *out) {
    if (!idx || idx->tag != ZV_INT || idx->u.i < 0) return 0;
    uint64_t u = (uint64_t)idx->u.i;
    if (u >= (uint64_t)ZV_LIST_MAX) return 0;
    *out = (size_t)u;
    return 1;
}

ZVal *zero_list_new(void) {
    return zv_list_new_tag(ZV_LIST);
}

ZVal *zero_list_get(const ZVal *h, const ZVal *idx) {
    ZList *list = zv_list_ref_tag(h, ZV_LIST);
    size_t i = 0;
    if (!list || !zv_list_index(idx, &i) || i >= list->len) return zero_nil();
    return list->items[i] ? list->items[i] : zero_nil();
}

ZVal *zero_list_set(const ZVal *h, const ZVal *idx, const ZVal *value) {
    ZList *list = zv_list_ref_tag(h, ZV_LIST);
    size_t i = 0;
    if (!list || !zv_list_index(idx, &i) || !zv_list_ensure(list, i + 1)) return zero_nil();
    while (list->len <= i) {
        list->items[list->len] = zero_nil();
        list->len++;
    }
    ZVal *stored = value ? (ZVal *)value : zero_nil();
    list->items[i] = stored;
    return stored;
}

ZVal *zero_list_child(const ZVal *h, const ZVal *idx) {
    ZList *list = zv_list_ref_tag(h, ZV_LIST);
    size_t i = 0;
    if (!list || !zv_list_index(idx, &i) || !zv_list_ensure(list, i + 1)) return zero_nil();
    while (list->len <= i) {
        list->items[list->len] = zero_nil();
        list->len++;
    }
    ZVal *cur = list->items[i];
    if (!cur || cur->tag == ZV_NIL) {
        ZVal *child = zero_list_new();
        if (!child || child->tag != ZV_LIST) return zero_nil();
        list->items[i] = child;
        return child;
    }
    if (cur->tag == ZV_LIST) return cur;
    return zero_nil();
}

ZVal *zero_list_len(const ZVal *h) {
    ZList *list = zv_list_ref_tag(h, ZV_LIST);
    return zero_int(list ? (int64_t)list->len : 0);
}

ZVal *zero_list_pop(const ZVal *h) {
    ZList *list = zv_list_ref_tag(h, ZV_LIST);
    if (!list || list->len == 0) return zero_nil();
    list->len--;
    ZVal *v = list->items[list->len];
    list->items[list->len] = NULL;
    return v ? v : zero_nil();
}

ZVal *zero_list_sort(const ZVal *h) {
    ZList *list = zv_list_ref_tag(h, ZV_LIST);
    if (!list) return zero_nil();
    zv_timsort(list->items, list->len);
    return (ZVal *)h;
}

/* ---- inspection ---- */

ZERO_HOT int32_t zero_tag(const ZVal *v) { return v ? v->tag : ZV_NIL; }

ZERO_HOT int32_t zero_truthy(const ZVal *v) {
    if (!v) return 0;
    switch (v->tag) {
        case ZV_INT: return v->u.i != 0;
        case ZV_FLOAT: return v->u.f != 0.0;
        case ZV_BOOL: return v->u.b != 0;
        case ZV_STR: return v->u.s.n > 0;
        case ZV_LIST: {
            ZList *list = zv_list_ref_tag(v, ZV_LIST);
            return list && list->len > 0;
        }
        default: return 0;
    }
}

ZERO_HOT int64_t zero_as_int(const ZVal *v) {
    return (v && v->tag == ZV_INT) ? v->u.i : 0;
}

ZERO_HOT int64_t zero_as_int_or(const ZVal *v, int64_t def) {
    return (v && v->tag == ZV_INT) ? v->u.i : def;
}

static const char *zv_type_name(const ZVal *v) {
    if (!v) return "nil";
    switch (v->tag) {
        case ZV_INT: return "int";
        case ZV_FLOAT: return "float";
        case ZV_BOOL: return "bool";
        case ZV_STR: return "str";
        case ZV_LIST: return "list";
        default: return "nil";
    }
}

/* Format a double like Rust's `f64::to_string` (shortest round-trip). */
static void zv_fmt_double(char *buf, size_t cap, double f) {
    if (isnan(f)) {
        snprintf(buf, cap, "NaN");
        return;
    }
    if (isinf(f)) {
        snprintf(buf, cap, f < 0 ? "-inf" : "inf");
        return;
    }
    if (f == 0.0) {
        snprintf(buf, cap, signbit(f) ? "-0" : "0");
        return;
    }
    for (int prec = 1; prec <= 17; prec++) {
        snprintf(buf, cap, "%.*g", prec, f);
        if (strtod(buf, NULL) == f) return;
    }
}

typedef struct {
    char *data;
    size_t len;
    size_t cap;
} ZvBuf;

static void zv_buf_reserve(ZvBuf *b, size_t extra) {
    if (extra > SIZE_MAX - b->len) {
        fputs(zv_lang_zh() ? "内存不足\n" : "out of memory\n", stderr);
        exit(1);
    }
    size_t need = b->len + extra;
    if (need <= b->cap) return;
    size_t cap = b->cap ? b->cap : 32;
    while (cap < need) {
        if (cap > SIZE_MAX / 2) {
            cap = need;
            break;
        }
        cap *= 2;
    }
    char *next = (char *)realloc(b->data, cap);
    if (!next) {
        fputs(zv_lang_zh() ? "内存不足\n" : "out of memory\n", stderr);
        exit(1);
    }
    b->data = next;
    b->cap = cap;
}

static void zv_buf_putn(ZvBuf *b, const char *s, size_t n) {
    if (n == 0) return;
    zv_buf_reserve(b, n);
    memcpy(b->data + b->len, s, n);
    b->len += n;
}

static void zv_buf_puts(ZvBuf *b, const char *s) {
    zv_buf_putn(b, s, strlen(s));
}

static void zv_buf_putc(ZvBuf *b, char c) {
    zv_buf_reserve(b, 1);
    b->data[b->len++] = c;
}

static void zv_buf_quoted(ZvBuf *b, const char *s, int64_t n) {
    zv_buf_putc(b, '"');
    for (int64_t i = 0; i < n; i++) {
        unsigned char c = (unsigned char)s[i];
        switch (c) {
            case '"': zv_buf_puts(b, "\\\""); break;
            case '\\': zv_buf_puts(b, "\\\\"); break;
            case '\n': zv_buf_puts(b, "\\n"); break;
            case '\r': zv_buf_puts(b, "\\r"); break;
            case '\t': zv_buf_puts(b, "\\t"); break;
            case '\0': zv_buf_puts(b, "\\0"); break;
            default: zv_buf_putc(b, (char)c); break;
        }
    }
    zv_buf_putc(b, '"');
}

#define ZV_REPR_MAX_DEPTH 16

static void zv_repr_into(
    const ZVal *v,
    ZvBuf *b,
    int depth,
    int64_t *seen,
    size_t seen_n
) {
    char buf[64];
    if (!v) {
        zv_buf_puts(b, "nil");
        return;
    }
    switch (v->tag) {
        case ZV_INT:
            snprintf(buf, sizeof buf, "%lld", (long long)v->u.i);
            zv_buf_puts(b, buf);
            return;
        case ZV_FLOAT:
            zv_fmt_double(buf, sizeof buf, v->u.f);
            zv_buf_puts(b, buf);
            return;
        case ZV_BOOL:
            zv_buf_puts(b, v->u.b ? "true" : "false");
            return;
        case ZV_STR:
            if (depth > 0) zv_buf_quoted(b, v->u.s.p, v->u.s.n);
            else zv_buf_putn(b, v->u.s.p, (size_t)v->u.s.n);
            return;
        case ZV_LIST: {
            if (depth >= ZV_REPR_MAX_DEPTH) {
                zv_buf_puts(b, "[...]");
                return;
            }
            int64_t h = v->u.i;
            for (size_t i = 0; i < seen_n; i++) {
                if (seen[i] == h) {
                    zv_buf_puts(b, "[...]");
                    return;
                }
            }
            ZList *list = zv_list_ref_tag(v, ZV_LIST);
            if (!list) {
                zv_buf_puts(b, "nil");
                return;
            }
            seen[seen_n] = h;
            zv_buf_putc(b, '[');
            for (size_t i = 0; i < list->len; i++) {
                if (i > 0) zv_buf_puts(b, ", ");
                zv_repr_into(list->items[i], b, depth + 1, seen, seen_n + 1);
            }
            zv_buf_putc(b, ']');
            return;
        }
        default:
            zv_buf_puts(b, "nil");
            return;
    }
}

/* Convert any ZVal to a heap-allocated C string. */
static char *zv_cstr(const ZVal *v) {
    ZvBuf b = {NULL, 0, 0};
    int64_t seen[ZV_REPR_MAX_DEPTH];
    zv_repr_into(v, &b, 0, seen, 0);
    char *out = zv_strdup_n(b.data ? b.data : "", (int64_t)b.len);
    free(b.data);
    return out;
}

/* ---- arithmetic ---- */

static int zv_is_num(const ZVal *v) {
    return v && (v->tag == ZV_INT || v->tag == ZV_FLOAT);
}

static double zv_num(const ZVal *v) {
    return v->tag == ZV_FLOAT ? v->u.f : (double)v->u.i;
}

ZERO_HOT ZVal *zero_add(const ZVal *a, const ZVal *b) {
    if (!a || !b) return zero_nil();
    if (a->tag == ZV_INT && b->tag == ZV_INT) return zero_int(a->u.i + b->u.i);
    if (zv_is_num(a) && zv_is_num(b)) return zero_float(zv_num(a) + zv_num(b));
    if (a->tag == ZV_STR || b->tag == ZV_STR) {
        char *sa = zv_cstr(a);
        char *sb = zv_cstr(b);
        size_t la = strlen(sa), lb = strlen(sb);
        char *buf = (char *)zv_malloc(la + lb + 1);
        memcpy(buf, sa, la);
        memcpy(buf + la, sb, lb + 1);
        ZVal *r = zero_str(buf, (int64_t)(la + lb));
        return r;
    }
    return zero_nil();
}

ZERO_HOT ZVal *zero_sub(const ZVal *a, const ZVal *b) {
    if (!zv_is_num(a) || !zv_is_num(b)) return zero_nil();
    if (a->tag == ZV_INT && b->tag == ZV_INT) return zero_int(a->u.i - b->u.i);
    return zero_float(zv_num(a) - zv_num(b));
}

ZERO_HOT ZVal *zero_mul(const ZVal *a, const ZVal *b) {
    if (!zv_is_num(a) || !zv_is_num(b)) return zero_nil();
    if (a->tag == ZV_INT && b->tag == ZV_INT) return zero_int(a->u.i * b->u.i);
    return zero_float(zv_num(a) * zv_num(b));
}

ZERO_HOT ZVal *zero_div(const ZVal *a, const ZVal *b) {
    if (!zv_is_num(a) || !zv_is_num(b)) return zero_nil();
    if (zv_num(b) == 0.0) return zero_nil();
    if (a->tag == ZV_INT && b->tag == ZV_INT) return zero_int(a->u.i / b->u.i);
    return zero_float(zv_num(a) / zv_num(b));
}

ZERO_HOT ZVal *zero_rem(const ZVal *a, const ZVal *b) {
    if (!zv_is_num(a) || !zv_is_num(b)) return zero_nil();
    if (zv_num(b) == 0.0) return zero_nil();
    if (a->tag == ZV_INT && b->tag == ZV_INT) return zero_int(a->u.i % b->u.i);
    return zero_float(fmod(zv_num(a), zv_num(b)));
}

ZERO_HOT ZVal *zero_neg(const ZVal *a) {
    if (!a) return zero_nil();
    if (a->tag == ZV_INT) return zero_int(-a->u.i);
    if (a->tag == ZV_FLOAT) return zero_float(-a->u.f);
    return zero_nil();
}

ZERO_HOT ZVal *zero_not(const ZVal *a) { return zero_bool(!zero_truthy(a)); }

/* ---- comparisons ---- */

static int zv_eq_raw(const ZVal *a, const ZVal *b) {
    if (!a || !b) return a == b;
    if (zv_is_num(a) && zv_is_num(b)) return zv_num(a) == zv_num(b);
    if (a->tag != b->tag) return 0;
    switch (a->tag) {
        case ZV_STR:
            return a->u.s.n == b->u.s.n &&
                   memcmp(a->u.s.p, b->u.s.p, (size_t)a->u.s.n) == 0;
        case ZV_BOOL:
            return a->u.b == b->u.b;
        case ZV_NIL:
            return 1;
        case ZV_LIST:
            return a->u.i == b->u.i;
        default:
            return 0;
    }
}

ZERO_HOT ZVal *zero_eq(const ZVal *a, const ZVal *b) { return zero_bool(zv_eq_raw(a, b)); }
ZERO_HOT ZVal *zero_ne(const ZVal *a, const ZVal *b) { return zero_bool(!zv_eq_raw(a, b)); }

/* Returns 1 when comparable (result in *out: -1/0/1), 0 otherwise. */
static int zv_cmp(const ZVal *a, const ZVal *b, int *out) {
    if (!a || !b) return 0;
    if (zv_is_num(a) && zv_is_num(b)) {
        double x = zv_num(a), y = zv_num(b);
        *out = x < y ? -1 : (x > y ? 1 : 0);
        return 1;
    }
    if (a->tag == ZV_STR && b->tag == ZV_STR) {
        int64_t n = a->u.s.n < b->u.s.n ? a->u.s.n : b->u.s.n;
        int c = memcmp(a->u.s.p, b->u.s.p, (size_t)n);
        if (c == 0) c = (a->u.s.n > b->u.s.n) - (a->u.s.n < b->u.s.n);
        *out = c < 0 ? -1 : (c > 0 ? 1 : 0);
        return 1;
    }
    return 0;
}

ZERO_HOT ZVal *zero_lt(const ZVal *a, const ZVal *b) {
    int c = 0;
    return zero_bool(zv_cmp(a, b, &c) && c < 0);
}

ZERO_HOT ZVal *zero_le(const ZVal *a, const ZVal *b) {
    int c = 0;
    return zero_bool(zv_cmp(a, b, &c) && c <= 0);
}

ZERO_HOT ZVal *zero_gt(const ZVal *a, const ZVal *b) {
    int c = 0;
    return zero_bool(zv_cmp(a, b, &c) && c > 0);
}

ZERO_HOT ZVal *zero_ge(const ZVal *a, const ZVal *b) {
    int c = 0;
    return zero_bool(zv_cmp(a, b, &c) && c >= 0);
}

void zero_check_step(int64_t step) {
    if (step == 0) {
        fputs(zv_lang_zh() ? "循环步长不能为 0\n" : "loop step cannot be zero\n", stderr);
        exit(1);
    }
}

/* ---- type checks and conversions ---- */

static void zv_fatal_type(const char *want, const ZVal *v) {
    if (zv_lang_zh()) {
        fprintf(stderr, "类型错误：期望 %s，实际 %s\n", want, zv_type_name(v));
    } else {
        fprintf(stderr, "type error: expected %s, got %s\n", want, zv_type_name(v));
    }
    exit(1);
}

void zero_check_type(const ZVal *v, int32_t ty) {
    int ok = 0;
    switch (ty) {
        case 1: ok = v && v->tag == ZV_INT; break;
        case 2: ok = v && v->tag == ZV_FLOAT; break;
        case 3: ok = v && v->tag == ZV_STR; break;
        case 4: ok = v && v->tag == ZV_BOOL; break;
        default: return;
    }
    if (!ok) {
        const char *want = ty == 1 ? "int" : ty == 2 ? "float" : ty == 3 ? "string" : "bool";
        zv_fatal_type(want, v);
    }
}

static char *zv_trim_dup(const char *s, int64_t n) {
    int64_t a = 0, b = n;
    while (a < b && isspace((unsigned char)s[a])) a++;
    while (b > a && isspace((unsigned char)s[b - 1])) b--;
    return zv_strdup_n(s + a, b - a);
}

static int zv_try_i64(const char *s, int64_t n, int64_t *out) {
    char *t = zv_trim_dup(s, n);
    if (*t == '\0') {
        return 0;
    }
    errno = 0;
    char *end = NULL;
    long long v = strtoll(t, &end, 10);
    int ok = (errno == 0 && end != t && *end == '\0');
    if (ok) *out = (int64_t)v;
    return ok;
}

static int zv_try_f64(const char *s, int64_t n, double *out) {
    char *t = zv_trim_dup(s, n);
    if (*t == '\0') {
        return 0;
    }
    errno = 0;
    char *end = NULL;
    double v = strtod(t, &end);
    int ok = (end != t && *end == '\0');
    if (ok) *out = v;
    return ok;
}

static ZVal *zv_parse_line(const char *s) {
    int64_t n = (int64_t)strlen(s);
    int64_t iv = 0;
    if (zv_try_i64(s, n, &iv)) return zero_int(iv);
    double fv = 0.0;
    if (zv_try_f64(s, n, &fv)) return zero_float(fv);
    char *t = zv_trim_dup(s, n);
    ZVal *r = NULL;
    if (strcmp(t, "true") == 0) r = zero_bool(1);
    else if (strcmp(t, "false") == 0) r = zero_bool(0);
    if (r) return r;
    return zero_str(s, n);
}

ZVal *zero_to_int(const ZVal *v) {
    if (!v) return zero_nil();
    switch (v->tag) {
        case ZV_INT: return zero_int(v->u.i);
        case ZV_FLOAT: return zero_int((int64_t)v->u.f);
        case ZV_BOOL: return zero_int(v->u.b ? 1 : 0);
        case ZV_STR: {
            int64_t n = 0;
            if (zv_try_i64(v->u.s.p, v->u.s.n, &n)) return zero_int(n);
            return zero_nil();
        }
        default: return zero_nil();
    }
}

ZVal *zero_to_float(const ZVal *v) {
    if (!v) return zero_nil();
    switch (v->tag) {
        case ZV_INT: return zero_float((double)v->u.i);
        case ZV_FLOAT: return zero_float(v->u.f);
        case ZV_BOOL: return zero_float(v->u.b ? 1.0 : 0.0);
        case ZV_STR: {
            double f = 0.0;
            if (zv_try_f64(v->u.s.p, v->u.s.n, &f)) return zero_float(f);
            return zero_nil();
        }
        default: return zero_nil();
    }
}

ZVal *zero_to_str(const ZVal *v) {
    char *s = zv_cstr(v);
    ZVal *r = zero_str(s, (int64_t)strlen(s));
    return r;
}

ZVal *zero_to_bool(const ZVal *v) { return zero_bool(zero_truthy(v)); }

/* ---- IO ---- */

static void zv_print_formatted(const char *fmt, int64_t fmt_len, ZVal **args, int64_t argc) {
    int64_t i = 0, ai = 0;
    while (i < fmt_len) {
        if (i + 1 < fmt_len && fmt[i] == '{' && fmt[i + 1] == '}') {
            if (ai < argc) {
                char *s = zv_cstr(args[ai++]);
                fputs(s, stdout);
            } else {
                fputs("{}", stdout);
            }
            i += 2;
        } else {
            fputc(fmt[i], stdout);
            i++;
        }
    }
    fflush(stdout);
}

void zero_print_fmt(const char *fmt, int64_t fmt_len, ZVal **args, int64_t argc) {
    zv_print_formatted(fmt, fmt_len, args, argc);
}

void zero_print_dyn(const ZVal *fmt, ZVal **args, int64_t argc) {
    char *s = zv_cstr(fmt);
    zv_print_formatted(s, (int64_t)strlen(s), args, argc);
}

ZVal *zero_input_s(void) {
    size_t cap = 64, len = 0;
    char *buf = (char *)malloc(cap);
    if (!buf) {
        fputs(zv_lang_zh() ? "内存不足\n" : "out of memory\n", stderr);
        exit(1);
    }
    int ch;
    while ((ch = fgetc(stdin)) != EOF && ch != '\n') {
        if (len + 2 >= cap) {
            cap *= 2;
            char *nb = (char *)realloc(buf, cap);
            if (!nb) {
                fputs(zv_lang_zh() ? "内存不足\n" : "out of memory\n", stderr);
                exit(1);
            }
            buf = nb;
        }
        buf[len++] = (char)ch;
    }
    while (len > 0 && (buf[len - 1] == '\r' || buf[len - 1] == '\n')) len--;
    buf[len] = '\0';
    ZVal *r = zv_parse_line(buf);
    return r;
}

ZVal *zero_input_fmt(const char *fmt, int64_t fmt_len, ZVal **args, int64_t argc) {
    zv_print_formatted(fmt, fmt_len, args, argc);
    return zero_input_s();
}

ZVal *zero_input_dyn(const ZVal *fmt, ZVal **args, int64_t argc) {
    zero_print_dyn(fmt, args, argc);
    return zero_input_s();
}

ZVal *zero_call_sys(const ZVal *cmd) {
    char *s = zv_cstr(cmd);
    int rc = system(s);
    return zero_int((int64_t)rc);
}

/* ---- UTF-8 helpers ---- */

static int zv_utf8_step(const unsigned char *p, int64_t remain) {
    unsigned char c = p[0];
    if ((c & 0xE0) == 0xC0 && remain >= 2) return 2;
    if ((c & 0xF0) == 0xE0 && remain >= 3) return 3;
    if ((c & 0xF8) == 0xF0 && remain >= 4) return 4;
    return 1;
}

static int64_t zv_utf8_count(const char *p, int64_t n) {
    int64_t i = 0, count = 0;
    while (i < n) {
        i += zv_utf8_step((const unsigned char *)(p + i), n - i);
        count++;
    }
    return count;
}

/* Byte offset of the idx-th char, or -1. */
static int64_t zv_utf8_offset(const char *p, int64_t n, int64_t idx) {
    int64_t i = 0, count = 0;
    while (i < n) {
        if (count == idx) return i;
        i += zv_utf8_step((const unsigned char *)(p + i), n - i);
        count++;
    }
    return -1;
}

int64_t zero_str_char_count(const ZVal *v) {
    if (!v || v->tag != ZV_STR) return 0;
    return zv_utf8_count(v->u.s.p, v->u.s.n);
}

ZVal *zero_str_char_at(const ZVal *v, int64_t idx) {
    if (!v || v->tag != ZV_STR || idx < 0) return zero_nil();
    int64_t off = zv_utf8_offset(v->u.s.p, v->u.s.n, idx);
    if (off < 0) return zero_nil();
    int len = zv_utf8_step((const unsigned char *)(v->u.s.p + off), v->u.s.n - off);
    return zero_str(v->u.s.p + off, len);
}

/* ---- lowlevel_math (same names as the Rust std header) ---- */

ZVal *zadd(const ZVal *a, const ZVal *b) { return zero_add(a, b); }
ZVal *zsub(const ZVal *a, const ZVal *b) { return zero_sub(a, b); }
ZVal *zmul(const ZVal *a, const ZVal *b) { return zero_mul(a, b); }
ZVal *zdiv(const ZVal *a, const ZVal *b) { return zero_div(a, b); }
ZVal *zrem(const ZVal *a, const ZVal *b) { return zero_rem(a, b); }
ZVal *zneg(const ZVal *a) { return zero_neg(a); }

ZVal *zsqrt(const ZVal *a) {
    if (!a) return zero_nil();
    if (a->tag == ZV_FLOAT) return a->u.f >= 0.0 ? zero_float(sqrt(a->u.f)) : zero_nil();
    if (a->tag == ZV_INT) return a->u.i >= 0 ? zero_float(sqrt((double)a->u.i)) : zero_nil();
    return zero_nil();
}

ZVal *zfloor(const ZVal *a) {
    if (!a) return zero_nil();
    if (a->tag == ZV_FLOAT) return zero_float(floor(a->u.f));
    if (a->tag == ZV_INT) return zero_int(a->u.i);
    return zero_nil();
}

ZVal *zceil(const ZVal *a) {
    if (!a) return zero_nil();
    if (a->tag == ZV_FLOAT) return zero_float(ceil(a->u.f));
    if (a->tag == ZV_INT) return zero_int(a->u.i);
    return zero_nil();
}

ZVal *zround(const ZVal *a) {
    if (!a) return zero_nil();
    if (a->tag == ZV_FLOAT) return zero_float(round(a->u.f));
    if (a->tag == ZV_INT) return zero_int(a->u.i);
    return zero_nil();
}

static int zv_int_arg(const ZVal *v, int64_t *out) {
    if (v && v->tag == ZV_INT) {
        *out = v->u.i;
        return 1;
    }
    return 0;
}

ZVal *zabs(const ZVal *a) {
    int64_t n = 0;
    if (!zv_int_arg(a, &n)) return zero_nil();
    return zero_int(n < 0 ? -n : n);
}

ZVal *zsign(const ZVal *a) {
    int64_t n = 0;
    if (!zv_int_arg(a, &n)) return zero_nil();
    return zero_int(n > 0 ? 1 : (n < 0 ? -1 : 0));
}

ZVal *zmax(const ZVal *a, const ZVal *b) {
    int64_t x = 0, y = 0;
    if (!zv_int_arg(a, &x) || !zv_int_arg(b, &y)) return zero_nil();
    return zero_int(x > y ? x : y);
}

ZVal *zmin(const ZVal *a, const ZVal *b) {
    int64_t x = 0, y = 0;
    if (!zv_int_arg(a, &x) || !zv_int_arg(b, &y)) return zero_nil();
    return zero_int(x < y ? x : y);
}

ZVal *zclamp(const ZVal *a, const ZVal *lo, const ZVal *hi) {
    int64_t x = 0, l = 0, h = 0;
    if (!zv_int_arg(a, &x) || !zv_int_arg(lo, &l) || !zv_int_arg(hi, &h)) return zero_nil();
    if (x < l) x = l;
    if (x > h) x = h;
    return zero_int(x);
}

ZVal *zpow(const ZVal *a, const ZVal *b) {
    int64_t base = 0, exp = 0;
    if (!zv_int_arg(a, &base) || !zv_int_arg(b, &exp)) return zero_nil();
    if (exp <= 0) return zero_int(1);
    uint64_t acc = 1, cur = (uint64_t)base;
    uint64_t e = (uint64_t)exp;
    while (e > 0) {
        if (e & 1) acc *= cur;
        cur *= cur;
        e >>= 1;
    }
    return zero_int((int64_t)acc);
}

ZVal *zfactorial(const ZVal *a) {
    int64_t n = 0;
    if (!zv_int_arg(a, &n)) return zero_nil();
    if (n <= 1) return zero_int(1);
    uint64_t acc = 1;
    for (int64_t k = 2; k <= n; k++) acc *= (uint64_t)k;
    return zero_int((int64_t)acc);
}

static int64_t zv_gcd(int64_t a, int64_t b) {
    if (a < 0) a = -a;
    if (b < 0) b = -b;
    while (b != 0) {
        int64_t t = a % b;
        a = b;
        b = t;
    }
    return a;
}

ZVal *zgcd(const ZVal *a, const ZVal *b) {
    int64_t x = 0, y = 0;
    if (!zv_int_arg(a, &x) || !zv_int_arg(b, &y)) return zero_nil();
    return zero_int(zv_gcd(x, y));
}

ZVal *zlcm(const ZVal *a, const ZVal *b) {
    int64_t x = 0, y = 0;
    if (!zv_int_arg(a, &x) || !zv_int_arg(b, &y)) return zero_nil();
    if (x == 0 || y == 0) return zero_int(0);
    int64_t d = zv_gcd(x, y);
    int64_t r = (x / d) * y;
    return zero_int(r < 0 ? -r : r);
}

ZVal *zis_even(const ZVal *a) {
    int64_t n = 0;
    if (!zv_int_arg(a, &n)) return zero_nil();
    return zero_bool(n % 2 == 0);
}

ZVal *zis_odd(const ZVal *a) {
    int64_t n = 0;
    if (!zv_int_arg(a, &n)) return zero_nil();
    return zero_bool(n % 2 != 0);
}

ZVal *zdigit_sum(const ZVal *a) {
    int64_t n = 0;
    if (!zv_int_arg(a, &n)) return zero_nil();
    if (n < 0) n = -n;
    int64_t s = 0;
    while (n != 0) {
        s += n % 10;
        n /= 10;
    }
    return zero_int(s);
}

/* ---- lowlevel_strings ---- */

ZVal *zlen(const ZVal *a) {
    if (!a || a->tag != ZV_STR) return zero_nil();
    return zero_int(zv_utf8_count(a->u.s.p, a->u.s.n));
}

ZVal *zupper(const ZVal *a) {
    char *s = zv_cstr(a);
    for (char *p = s; *p; p++) *p = (char)toupper((unsigned char)*p);
    ZVal *r = zero_str(s, (int64_t)strlen(s));
    return r;
}

ZVal *zlower(const ZVal *a) {
    char *s = zv_cstr(a);
    for (char *p = s; *p; p++) *p = (char)tolower((unsigned char)*p);
    ZVal *r = zero_str(s, (int64_t)strlen(s));
    return r;
}

ZVal *ztrim(const ZVal *a) {
    char *s = zv_cstr(a);
    int64_t n = (int64_t)strlen(s);
    int64_t lo = 0, hi = n;
    while (lo < hi && isspace((unsigned char)s[lo])) lo++;
    while (hi > lo && isspace((unsigned char)s[hi - 1])) hi--;
    ZVal *r = zero_str(s + lo, hi - lo);
    return r;
}

static int zv_str_contains(const ZVal *a, const ZVal *b) {
    char *sa = zv_cstr(a);
    char *sb = zv_cstr(b);
    int ok = strstr(sa, sb) != NULL;
    return ok;
}

ZVal *zcontains(const ZVal *a, const ZVal *b) {
    return zero_bool(zv_str_contains(a, b));
}

ZVal *zstartswith(const ZVal *a, const ZVal *b) {
    char *sa = zv_cstr(a);
    char *sb = zv_cstr(b);
    size_t la = strlen(sa), lb = strlen(sb);
    int ok = la >= lb && memcmp(sa, sb, lb) == 0;
    return zero_bool(ok);
}

ZVal *zendswith(const ZVal *a, const ZVal *b) {
    char *sa = zv_cstr(a);
    char *sb = zv_cstr(b);
    size_t la = strlen(sa), lb = strlen(sb);
    int ok = la >= lb && memcmp(sa + la - lb, sb, lb) == 0;
    return zero_bool(ok);
}

ZVal *zis_empty(const ZVal *a) {
    char *s = zv_cstr(a);
    int ok = s[0] == '\0';
    return zero_bool(ok);
}

ZVal *zchar_at(const ZVal *a, const ZVal *i) {
    if (!a || a->tag != ZV_STR || !i || i->tag != ZV_INT) return zero_nil();
    int64_t idx = i->u.i < 0 ? 0 : i->u.i;
    int64_t off = zv_utf8_offset(a->u.s.p, a->u.s.n, idx);
    if (off < 0) return zero_nil();
    int len = zv_utf8_step((const unsigned char *)(a->u.s.p + off), a->u.s.n - off);
    return zero_str(a->u.s.p + off, len);
}

ZVal *zsubstr(const ZVal *a, const ZVal *start, const ZVal *len) {
    if (!a || a->tag != ZV_STR || !start || start->tag != ZV_INT || !len || len->tag != ZV_INT)
        return zero_nil();
    int64_t n = zv_utf8_count(a->u.s.p, a->u.s.n);
    int64_t st = start->u.i < 0 ? 0 : start->u.i;
    int64_t l = len->u.i < 0 ? 0 : len->u.i;
    if (st > n) return zero_nil();
    int64_t en = l > n - st ? n : st + l;
    int64_t boff = zv_utf8_offset(a->u.s.p, a->u.s.n, st);
    int64_t eoff = zv_utf8_offset(a->u.s.p, a->u.s.n, en);
    if (boff < 0) boff = a->u.s.n;
    if (eoff < 0) eoff = a->u.s.n;
    return zero_str(a->u.s.p + boff, eoff - boff);
}

ZVal *zreplace(const ZVal *a, const ZVal *from, const ZVal *to) {
    char *sa = zv_cstr(a);
    char *sf = zv_cstr(from);
    char *st = zv_cstr(to);
    size_t la = strlen(sa), lf = strlen(sf), lt = strlen(st);
    if (lf == 0) {
        size_t cap = la * (lt + 1) + 1;
        char *buf = (char *)zv_malloc(cap);
        size_t pos = 0;
        for (size_t i = 0; i < la; i++) {
            memcpy(buf + pos, st, lt);
            pos += lt;
            buf[pos++] = sa[i];
        }
        memcpy(buf + pos, st, lt);
        pos += lt;
        buf[pos] = '\0';
        ZVal *r = zero_str(buf, (int64_t)pos);
        return r;
    }
    size_t count = 0;
    for (size_t i = 0; i + lf <= la;) {
        if (memcmp(sa + i, sf, lf) == 0) {
            count++;
            i += lf;
        } else {
            i++;
        }
    }
    size_t cap = la + count * (lt > lf ? lt - lf : 0) + 1;
    char *buf = (char *)zv_malloc(cap);
    size_t pos = 0;
    for (size_t i = 0; i < la;) {
        if (i + lf <= la && memcmp(sa + i, sf, lf) == 0) {
            memcpy(buf + pos, st, lt);
            pos += lt;
            i += lf;
        } else {
            buf[pos++] = sa[i++];
        }
    }
    buf[pos] = '\0';
    ZVal *r = zero_str(buf, (int64_t)pos);
    return r;
}

ZVal *zrepeat(const ZVal *a, const ZVal *n) {
    if (!a || a->tag != ZV_STR || !n || n->tag != ZV_INT) return zero_nil();
    int64_t k = n->u.i;
    if (k <= 0) return zero_str("", 0);
    size_t l = (size_t)a->u.s.n;
    if (l > 0 && (uint64_t)k > (uint64_t)SIZE_MAX / (uint64_t)l) return zero_nil();
    size_t total = l * (size_t)k;
    if (total > (size_t)INT64_MAX) return zero_nil();
    char *buf = (char *)zv_malloc(total + 1);
    for (int64_t i = 0; i < k; i++) memcpy(buf + (size_t)i * l, a->u.s.p, l);
    buf[total] = '\0';
    ZVal *r = zero_str(buf, (int64_t)total);
    return r;
}

ZVal *zreverse(const ZVal *a) {
    char *s = zv_cstr(a);
    int64_t n = (int64_t)strlen(s);
    int64_t count = zv_utf8_count(s, n);
    char *buf = (char *)zv_malloc((size_t)n + 1);
    int64_t pos = 0;
    for (int64_t idx = count - 1; idx >= 0; idx--) {
        int64_t off = zv_utf8_offset(s, n, idx);
        int len = zv_utf8_step((const unsigned char *)(s + off), n - off);
        memcpy(buf + pos, s + off, (size_t)len);
        pos += len;
    }
    buf[pos] = '\0';
    ZVal *r = zero_str(buf, pos);
    return r;
}

ZVal *zindex_of(const ZVal *a, const ZVal *b) {
    if (!a || a->tag != ZV_STR || !b || b->tag != ZV_STR) return zero_nil();
    /* byte search using lengths (strings may contain NUL) */
    int64_t la = a->u.s.n, lb = b->u.s.n;
    if (lb == 0) return zero_int(0);
    for (int64_t i = 0; i + lb <= la; i++) {
        if (memcmp(a->u.s.p + i, b->u.s.p, (size_t)lb) == 0) {
            return zero_int(zv_utf8_count(a->u.s.p, i));
        }
    }
    return zero_int(-1);
}

ZVal *zcount(const ZVal *a, const ZVal *b) {
    char *sa = zv_cstr(a);
    char *sb = zv_cstr(b);
    size_t la = strlen(sa), lb = strlen(sb);
    int64_t count = 0;
    if (lb == 0) {
        count = (int64_t)la + 1;
    } else {
        for (size_t i = 0; i + lb <= la;) {
            if (memcmp(sa + i, sb, lb) == 0) {
                count++;
                i += lb;
            } else {
                i++;
            }
        }
    }
    return zero_int(count);
}

/* ---- bootstrap runtime (self-hosted compiler support) ---- */

static int zv_boot_argc = 0;
static char **zv_boot_argv = NULL;

void zero_set_args(int argc, char **argv) {
    zv_boot_argc = argc;
    zv_boot_argv = argv;
}

ZVal *zero_boot_argc(void) {
    return zero_int(zv_boot_argc > 1 ? (int64_t)(zv_boot_argc - 1) : 0);
}

ZVal *zero_boot_arg(const ZVal *idx) {
    int64_t i = (idx && idx->tag == ZV_INT) ? idx->u.i : 0;
    if (i < 0 || !zv_boot_argv || i + 1 >= zv_boot_argc) return zero_str("", 0);
    const char *s = zv_boot_argv[i + 1];
    return zero_str(s ? s : "", (int64_t)(s ? strlen(s) : 0));
}

ZVal *zero_boot_locale(void) {
    return zero_str(zv_lang_zh() ? "zh-CN" : "en", zv_lang_zh() ? 5 : 2);
}

static char *zv_boot_path(const ZVal *v) {
    if (!v || v->tag != ZV_STR) return zv_strdup_n("", 0);
    return zv_strdup_n(v->u.s.p, v->u.s.n);
}

ZVal *zero_boot_read_file(const ZVal *path) {
    char *p = zv_boot_path(path);
    FILE *f = fopen(p, "rb");
    if (!f) return zero_nil();
    if (fseek(f, 0, SEEK_END) != 0) {
        fclose(f);
        return zero_nil();
    }
    long sz = ftell(f);
    if (sz < 0) {
        fclose(f);
        return zero_nil();
    }
    rewind(f);
    char *buf = (char *)malloc((size_t)sz + 1);
    if (!buf) {
        fclose(f);
        return zero_nil();
    }
    size_t n = fread(buf, 1, (size_t)sz, f);
    int read_failed = ferror(f);
    fclose(f);
    if (read_failed || n != (size_t)sz) {
        free(buf);
        return zero_nil();
    }
    buf[n] = '\0';
    ZVal *r = zero_str(buf, (int64_t)n);
    free(buf);
    return r;
}

ZVal *zero_boot_write_file(const ZVal *path, const ZVal *text) {
    if (!path || path->tag != ZV_STR) return zero_bool(0);
    char *p = zv_boot_path(path);
    FILE *f = fopen(p, "wb");
    if (!f) return zero_bool(0);
    int ok = 1;
    if (text && text->tag == ZV_STR) {
        if (text->u.s.n > 0
            && fwrite(text->u.s.p, 1, (size_t)text->u.s.n, f) != (size_t)text->u.s.n) {
            ok = 0;
        }
    } else {
        const char *s = zv_cstr(text);
        if (fputs(s, f) == EOF) ok = 0;
    }
    if (fclose(f) != 0) ok = 0;
    return zero_bool(ok);
}

ZVal *zero_boot_exit(const ZVal *code) {
    int c = (code && code->tag == ZV_INT) ? (int)code->u.i : 1;
    exit(c);
    return zero_nil();
}

ZVal *zero_boot_eprint(const ZVal *v) {
    if (v && v->tag == ZV_STR) {
        if (v->u.s.n > 0) fwrite(v->u.s.p, 1, (size_t)v->u.s.n, stderr);
    } else {
        fputs(zv_cstr(v), stderr);
    }
    fflush(stderr);
    return zero_nil();
}

/* Legacy `import boot` list API. It now shares the same ZV_LIST handles as
 * the first-class list syntax, so either API can inspect the same values. */
ZVal *zero_boot_list_new(void) {
    return zero_list_new();
}

ZVal *zero_boot_list_push(const ZVal *h, const ZVal *v) {
    ZList *list = zv_list_ref_tag(h, ZV_LIST);
    if (!list || list->len >= ZV_LIST_MAX) return zero_nil();
    zero_list_set(h, zero_int((int64_t)list->len), v);
    return zero_nil();
}

ZVal *zero_boot_list_len(const ZVal *h) {
    return zero_list_len(h);
}

ZVal *zero_boot_list_get(const ZVal *h, const ZVal *idx) {
    return zero_list_get(h, idx);
}

ZVal *zero_boot_list_set(const ZVal *h, const ZVal *idx, const ZVal *v) {
    zero_list_set(h, idx, v);
    return zero_nil();
}

ZVal *zero_boot_list_pop(const ZVal *h) {
    return zero_list_pop(h);
}

/* Mutable string builders returned as integer handles (1-based). */
typedef struct {
    char *buf;
    size_t len;
    size_t cap;
} ZBootSb;

static ZBootSb **zv_boot_sbs = NULL;
static size_t zv_boot_sbs_len = 0;
static size_t zv_boot_sbs_cap = 0;

static ZBootSb *zv_boot_sb_ref(const ZVal *handle) {
    if (!handle || handle->tag != ZV_INT) return NULL;
    int64_t h = handle->u.i;
    if (h < 1 || (size_t)h > zv_boot_sbs_len) return NULL;
    return zv_boot_sbs[h - 1];
}

ZVal *zero_boot_sb_new(void) {
    if (zv_boot_sbs_len == zv_boot_sbs_cap) {
        size_t cap = zv_boot_sbs_cap ? zv_boot_sbs_cap * 2 : 16;
        ZBootSb **nb = (ZBootSb **)realloc(zv_boot_sbs, cap * sizeof(ZBootSb *));
        if (!nb) return zero_nil();
        zv_boot_sbs = nb;
        zv_boot_sbs_cap = cap;
    }
    ZBootSb *sb = (ZBootSb *)calloc(1, sizeof(ZBootSb));
    if (!sb) return zero_nil();
    zv_boot_sbs[zv_boot_sbs_len++] = sb;
    return zero_int((int64_t)zv_boot_sbs_len);
}

static void zv_boot_sb_write(ZBootSb *sb, const char *p, size_t n) {
    if (n > SIZE_MAX - sb->len - 1) return;
    size_t need = sb->len + n + 1;
    if (need > sb->cap) {
        size_t cap = sb->cap ? sb->cap : 64;
        while (cap < need) {
            if (cap > SIZE_MAX / 2) {
                cap = need;
                break;
            }
            cap *= 2;
        }
        char *nb = (char *)realloc(sb->buf, cap);
        if (!nb) return;
        sb->buf = nb;
        sb->cap = cap;
    }
    if (n > 0 && p) memcpy(sb->buf + sb->len, p, n);
    sb->len += n;
    sb->buf[sb->len] = '\0';
}

ZVal *zero_boot_sb_append(const ZVal *h, const ZVal *v) {
    ZBootSb *sb = zv_boot_sb_ref(h);
    if (!sb) return zero_nil();
    if (v && v->tag == ZV_STR) {
        zv_boot_sb_write(sb, v->u.s.p, (size_t)v->u.s.n);
    } else {
        const char *s = zv_cstr(v);
        zv_boot_sb_write(sb, s, strlen(s));
    }
    return zero_nil();
}

ZVal *zero_boot_sb_append_int(const ZVal *h, const ZVal *v) {
    ZBootSb *sb = zv_boot_sb_ref(h);
    if (!sb) return zero_nil();
    int64_t n = 0;
    if (v && v->tag == ZV_INT) n = v->u.i;
    else if (v && v->tag == ZV_BOOL) n = v->u.b ? 1 : 0;
    char tmp[32];
    int len = snprintf(tmp, sizeof tmp, "%lld", (long long)n);
    if (len > 0) zv_boot_sb_write(sb, tmp, (size_t)len);
    return zero_nil();
}

ZVal *zero_boot_sb_finish(const ZVal *h) {
    ZBootSb *sb = zv_boot_sb_ref(h);
    if (!sb) return zero_str("", 0);
    return zero_str(sb->buf ? sb->buf : "", (int64_t)sb->len);
}

ZVal *zero_boot_char_code_at(const ZVal *s, const ZVal *idx) {
    if (!s || s->tag != ZV_STR || !idx || idx->tag != ZV_INT) return zero_int(-1);
    int64_t off = zv_utf8_offset(s->u.s.p, s->u.s.n, idx->u.i);
    if (off < 0) return zero_int(-1);
    const unsigned char *p = (const unsigned char *)(s->u.s.p + off);
    int step = zv_utf8_step(p, s->u.s.n - off);
    int64_t cp = 0;
    if (step == 1) {
        cp = p[0];
    } else if (step == 2) {
        cp = ((int64_t)(p[0] & 0x1F) << 6) | (int64_t)(p[1] & 0x3F);
    } else if (step == 3) {
        cp = ((int64_t)(p[0] & 0x0F) << 12) | ((int64_t)(p[1] & 0x3F) << 6)
             | (int64_t)(p[2] & 0x3F);
    } else {
        cp = ((int64_t)(p[0] & 0x07) << 18) | ((int64_t)(p[1] & 0x3F) << 12)
             | ((int64_t)(p[2] & 0x3F) << 6) | (int64_t)(p[3] & 0x3F);
    }
    return zero_int(cp);
}

ZVal *zero_boot_chr(const ZVal *n) {
    int64_t cp = (n && n->tag == ZV_INT) ? n->u.i : 0;
    if (cp < 0) cp = 0;
    if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) cp = 0xFFFD;
    char buf[4];
    int len = 0;
    if (cp < 0x80) {
        buf[0] = (char)cp;
        len = 1;
    } else if (cp < 0x800) {
        buf[0] = (char)(0xC0 | (cp >> 6));
        buf[1] = (char)(0x80 | (cp & 0x3F));
        len = 2;
    } else if (cp < 0x10000) {
        buf[0] = (char)(0xE0 | (cp >> 12));
        buf[1] = (char)(0x80 | ((cp >> 6) & 0x3F));
        buf[2] = (char)(0x80 | (cp & 0x3F));
        len = 3;
    } else {
        buf[0] = (char)(0xF0 | (cp >> 18));
        buf[1] = (char)(0x80 | ((cp >> 12) & 0x3F));
        buf[2] = (char)(0x80 | ((cp >> 6) & 0x3F));
        buf[3] = (char)(0x80 | (cp & 0x3F));
        len = 4;
    }
    return zero_str(buf, len);
}

ZVal *zero_boot_byte_len(const ZVal *s) {
    if (!s || s->tag != ZV_STR) return zero_int(0);
    return zero_int(s->u.s.n);
}

ZVal *zero_boot_byte_at(const ZVal *s, const ZVal *idx) {
    if (!s || s->tag != ZV_STR || !idx || idx->tag != ZV_INT) return zero_int(-1);
    int64_t i = idx->u.i;
    if (i < 0 || i >= s->u.s.n) return zero_int(-1);
    return zero_int((unsigned char)s->u.s.p[i]);
}

ZVal *zero_boot_byte_substr(const ZVal *s, const ZVal *start, const ZVal *len) {
    if (!s || s->tag != ZV_STR || !start || start->tag != ZV_INT || !len
        || len->tag != ZV_INT) {
        return zero_str("", 0);
    }
    int64_t st = start->u.i < 0 ? 0 : start->u.i;
    if (st > s->u.s.n) st = s->u.s.n;
    int64_t l = len->u.i < 0 ? 0 : len->u.i;
    if (l > s->u.s.n - st) l = s->u.s.n - st;
    return zero_str(s->u.s.p + st, l);
}

/* ---- bootstrap maps / environment / paths ---- */

ZVal *zero_boot_env(const ZVal *name) {
    const char *n = zv_cstr(name);
    const char *v = getenv(n);
    if (!v) return zero_nil();
    return zero_str(v, (int64_t)strlen(v));
}

ZVal *zero_boot_file_exists(const ZVal *path) {
    if (!path || path->tag != ZV_STR) return zero_bool(0);
    char *p = zv_boot_path(path);
    FILE *f = fopen(p, "rb");
    if (!f) return zero_bool(0);
    fclose(f);
    return zero_bool(1);
}

ZVal *zero_boot_current_dir(void) {
    char buf[4096];
#ifdef _WIN32
    if (!_getcwd(buf, (int)sizeof buf)) return zero_nil();
#else
    if (!getcwd(buf, sizeof buf)) return zero_nil();
#endif
    return zero_str(buf, (int64_t)strlen(buf));
}

typedef struct {
    char *key;
    ZVal *val;
    int state; /* 0 empty, 1 used, 2 deleted */
} ZBootMapEntry;

typedef struct {
    ZBootMapEntry *entries;
    size_t cap;
    size_t len;
} ZBootMap;

static ZBootMap **zv_boot_maps = NULL;
static size_t zv_boot_maps_len = 0;
static size_t zv_boot_maps_cap = 0;

static uint64_t zv_boot_hash(const char *s, size_t n) {
    uint64_t h = 1469598103934665603ULL;
    for (size_t i = 0; i < n; i++) {
        h ^= (uint64_t)(unsigned char)s[i];
        h *= 1099511628211ULL;
    }
    return h;
}

static ZBootMap *zv_boot_map_ref(const ZVal *handle) {
    if (!handle || handle->tag != ZV_INT) return NULL;
    int64_t h = handle->u.i;
    if (h < 1 || (size_t)h > zv_boot_maps_len) return NULL;
    return zv_boot_maps[h - 1];
}

ZVal *zero_boot_map_new(void) {
    if (zv_boot_maps_len == zv_boot_maps_cap) {
        size_t cap = zv_boot_maps_cap ? zv_boot_maps_cap * 2 : 16;
        ZBootMap **nm = (ZBootMap **)realloc(zv_boot_maps, cap * sizeof(ZBootMap *));
        if (!nm) return zero_nil();
        zv_boot_maps = nm;
        zv_boot_maps_cap = cap;
    }
    ZBootMap *m = (ZBootMap *)calloc(1, sizeof(ZBootMap));
    if (!m) return zero_nil();
    zv_boot_maps[zv_boot_maps_len++] = m;
    return zero_int((int64_t)zv_boot_maps_len);
}

static void zv_boot_map_rehash(ZBootMap *m, size_t newcap) {
    ZBootMapEntry *ne = (ZBootMapEntry *)calloc(newcap, sizeof(ZBootMapEntry));
    if (!ne) return;
    ZBootMapEntry *old = m->entries;
    size_t oldcap = m->cap;
    m->entries = ne;
    m->cap = newcap;
    m->len = 0;
    for (size_t i = 0; i < oldcap; i++) {
        if (!old || old[i].state != 1) continue;
        size_t mask = newcap - 1;
        const char *key = old[i].key;
        size_t klen = strlen(key);
        size_t pos = (size_t)(zv_boot_hash(key, klen) & mask);
        while (ne[pos].state == 1) pos = (pos + 1) & mask;
        ne[pos] = old[i];
        ne[pos].state = 1;
        m->len++;
    }
    free(old);
}

static ZBootMapEntry *zv_boot_map_find(ZBootMap *m, const char *key, size_t klen) {
    if (!m || m->cap == 0) return NULL;
    size_t mask = m->cap - 1;
    size_t pos = (size_t)(zv_boot_hash(key, klen) & mask);
    while (m->entries[pos].state != 0) {
        if (m->entries[pos].state == 1 && strlen(m->entries[pos].key) == klen
            && memcmp(m->entries[pos].key, key, klen) == 0) {
            return &m->entries[pos];
        }
        pos = (pos + 1) & mask;
    }
    return NULL;
}

ZVal *zero_boot_map_set(const ZVal *h, const ZVal *keyv, const ZVal *val) {
    ZBootMap *m = zv_boot_map_ref(h);
    if (!m) return zero_nil();
    const char *key = zv_cstr(keyv);
    size_t klen = strlen(key);
    if (m->cap == 0 || (m->len + 1) * 10 >= m->cap * 7) {
        size_t newcap = m->cap ? m->cap * 2 : 16;
        zv_boot_map_rehash(m, newcap);
    }
    if (!m->entries || m->cap == 0) return zero_nil();
    size_t mask = m->cap - 1;
    size_t pos = (size_t)(zv_boot_hash(key, klen) & mask);
    size_t first_del = (size_t)-1;
    while (m->entries[pos].state != 0) {
        if (m->entries[pos].state == 1 && strlen(m->entries[pos].key) == klen
            && memcmp(m->entries[pos].key, key, klen) == 0) {
            m->entries[pos].val = val ? (ZVal *)val : zero_nil();
            return zero_nil();
        }
        if (m->entries[pos].state == 2 && first_del == (size_t)-1) first_del = pos;
        pos = (pos + 1) & mask;
    }
    if (first_del != (size_t)-1) pos = first_del;
    m->entries[pos].key = zv_strdup_n(key, (int64_t)klen);
    m->entries[pos].val = val ? (ZVal *)val : zero_nil();
    m->entries[pos].state = 1;
    m->len++;
    return zero_nil();
}

ZVal *zero_boot_map_get(const ZVal *h, const ZVal *keyv) {
    ZBootMap *m = zv_boot_map_ref(h);
    if (!m) return zero_nil();
    const char *key = zv_cstr(keyv);
    ZBootMapEntry *e = zv_boot_map_find(m, key, strlen(key));
    return e && e->val ? e->val : zero_nil();
}

ZVal *zero_boot_map_has(const ZVal *h, const ZVal *keyv) {
    ZBootMap *m = zv_boot_map_ref(h);
    if (!m) return zero_bool(0);
    const char *key = zv_cstr(keyv);
    return zero_bool(zv_boot_map_find(m, key, strlen(key)) != NULL);
}

ZVal *zero_boot_map_del(const ZVal *h, const ZVal *keyv) {
    ZBootMap *m = zv_boot_map_ref(h);
    if (!m) return zero_bool(0);
    const char *key = zv_cstr(keyv);
    ZBootMapEntry *e = zv_boot_map_find(m, key, strlen(key));
    if (!e) return zero_bool(0);
    e->state = 2;
    e->val = NULL;
    if (m->len > 0) m->len--;
    return zero_bool(1);
}

ZVal *zero_boot_map_len(const ZVal *h) {
    ZBootMap *m = zv_boot_map_ref(h);
    return zero_int(m ? (int64_t)m->len : 0);
}

/* ---- lowlevel_sys ---- */

#ifdef _WIN32
#define ZV_SEP '\\'
#else
#define ZV_SEP '/'
#endif

ZVal *zpath_join(const ZVal *a, const ZVal *b) {
    char *left = zv_cstr(a);
    char *right = zv_cstr(b);
    size_t ll = strlen(left), rl = strlen(right);
    if (ll == 0) {
        ZVal *r = zero_str(right, (int64_t)rl);
        return r;
    }
    if (rl == 0) {
        ZVal *r = zero_str(left, (int64_t)ll);
        return r;
    }
    int le = left[ll - 1] == '/' || left[ll - 1] == '\\';
    int rs = right[0] == '/' || right[0] == '\\';
    size_t need = ll + rl + 2;
    char *buf = (char *)zv_malloc(need);
    memcpy(buf, left, ll);
    size_t pos = ll;
    if (!le && !rs) buf[pos++] = ZV_SEP;
    memcpy(buf + pos, right, rl);
    pos += rl;
    buf[pos] = '\0';
    ZVal *r = zero_str(buf, (int64_t)pos);
    return r;
}

ZVal *zformat_path(const ZVal *a) {
    char *s = zv_cstr(a);
    size_t n = strlen(s);
    char *out = (char *)zv_malloc(n + 2);
    size_t pos = 0;
    int prev_sep = 0;
    for (size_t i = 0; i < n; i++) {
        char c = s[i];
        if (c == '/' || c == '\\') {
            if (!prev_sep) out[pos++] = ZV_SEP;
            prev_sep = 1;
        } else {
            out[pos++] = c;
            prev_sep = 0;
        }
    }
    while (pos > 0 && out[pos - 1] == ZV_SEP) pos--;
    if (pos == 0) {
        out[pos++] = ZV_SEP;
    } else if (pos == 2 && isalpha((unsigned char)out[0]) && out[1] == ':') {
        out[pos++] = ZV_SEP;
    }
    out[pos] = '\0';
    ZVal *r = zero_str(out, (int64_t)pos);
    return r;
}

ZVal *zuser_path(void) {
#ifdef _WIN32
    const char *home = getenv("USERPROFILE");
#else
    const char *home = getenv("HOME");
#endif
    if (!home) return zero_nil();
    return zero_str(home, (int64_t)strlen(home));
}

ZVal *ztaskkill(const ZVal *a) {
    int ok = 0;
    if (a && a->tag == ZV_INT) {
        char cmd[128];
#ifdef _WIN32
        snprintf(cmd, sizeof cmd, "taskkill /F /PID %lld >NUL 2>NUL", (long long)a->u.i);
#else
        snprintf(cmd, sizeof cmd, "kill -9 %lld >/dev/null 2>&1", (long long)a->u.i);
#endif
        ok = system(cmd) == 0;
    } else if (a && a->tag == ZV_STR) {
        char *name = zv_cstr(a);
        size_t n = strlen(name) + 128;
        char *cmd = (char *)zv_malloc(n);
#ifdef _WIN32
        snprintf(cmd, n, "taskkill /F /IM \"%s\" >NUL 2>NUL", name);
#else
        snprintf(cmd, n, "pkill -9 \"%s\" >/dev/null 2>&1", name);
#endif
        ok = system(cmd) == 0;
    }
    return zero_bool(ok);
}

/* ---- lowlevel_sleep ---- */

ZVal *zsleep(const ZVal *ms) {
    int64_t d = 0;
    if (ms && ms->tag == ZV_INT && ms->u.i > 0) d = ms->u.i;
    else if (ms && ms->tag == ZV_FLOAT && ms->u.f > 0.0) d = (int64_t)ms->u.f;
#ifdef _WIN32
    Sleep((DWORD)d);
#else
    usleep((useconds_t)(d * 1000));
#endif
    return zero_nil();
}
