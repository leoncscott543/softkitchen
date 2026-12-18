#ifndef HALO_CORE_H
#define HALO_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct halo_view halo_view;
typedef struct { const uint8_t *data; size_t len; } halo_span;
typedef struct {
    uint64_t epoch, nanos;
    uint32_t id, body, offset, len;
    halo_span kind, name, ty;
} halo_record;
typedef struct { uint64_t rows, bytes, first_ns, last_ns; } halo_totals;

/* Keep the complete input alive and immutable until close. Open returns
   NULL on invalid data. Close exactly once, after all readers finish. */
halo_view *halo_open(halo_span input);
void halo_close(halo_view *view);

/* Return 1 on success, 0 on failure. Output objects must be writable,
   aligned and disjoint from all inputs. A failed call leaves output intact.
   All spans are borrowed and have explicit lengths. Never free them. */
int32_t halo_row(const halo_view *view, uint32_t id, halo_record *out);
/* Offset is relative to the record. Advance by out->len for the next block. */
int32_t halo_chunk(const halo_view *view, uint32_t id, uint32_t offset, halo_span *out);
/* A zero-length kind selects all rows. Bytes counts overlapping ranges. */
int32_t halo_measure(const halo_view *view, halo_span kind, halo_totals *out);

#ifdef __cplusplus
}
#endif
#endif
