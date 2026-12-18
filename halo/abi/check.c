/* Exercise a Rust view of one C-owned mapping. See check.sh for the fixture. */
#include "halo.h"
#include <stdio.h>
#include <string.h>
#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#else
#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
#endif

/* Zig's optimized build can define NDEBUG. Always execute every check. */
#define CHECK(test) do { \
    if (!(test)) { \
        fprintf(stderr, "Line %d failed  %s\n", __LINE__, #test); \
        return 1; \
    } \
} while (0)

static int inside(halo_span input, halo_span span) {
    uintptr_t offset = (uintptr_t)span.data - (uintptr_t)input.data;
    return offset <= input.len && span.len <= input.len - offset;
}

int main(int argc, char **argv) {
    CHECK(argc == 2);
#ifdef _WIN32
    HANDLE file = CreateFileA(argv[1], GENERIC_READ, FILE_SHARE_READ, NULL,
                              OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
    LARGE_INTEGER info;
    CHECK(file != INVALID_HANDLE_VALUE && GetFileSizeEx(file, &info) && info.QuadPart > 0);
    size_t size = (size_t)info.QuadPart;
    HANDLE section = CreateFileMappingW(file, NULL, PAGE_READONLY, 0, 0, NULL);
    CHECK(section != NULL);
    void *map = MapViewOfFile(section, FILE_MAP_READ, 0, 0, 0);
    CHECK(map != NULL);
#else
    int fd = open(argv[1], O_RDONLY);
    struct stat info;
    CHECK(fd >= 0 && fstat(fd, &info) == 0 && info.st_size > 0);
    size_t size = (size_t)info.st_size;
    void *map = mmap(NULL, size, PROT_READ, MAP_PRIVATE, fd, 0);
    CHECK(map != MAP_FAILED && close(fd) == 0);
#endif
    halo_span input = {map, size};
    CHECK(!halo_open((halo_span){NULL, size}));
    CHECK(!halo_open((halo_span){map, size - 1}));
    halo_view *view = halo_open(input);
    CHECK(view);

    halo_totals all = {0}, files = {0};
    CHECK(halo_measure(view, (halo_span){0}, &all));
    CHECK(halo_measure(view, (halo_span){(const uint8_t *)"file", 4}, &files));
    CHECK(files.rows == 2 && files.bytes == 2 * (131072 + 3));
    CHECK(!halo_measure(view, (halo_span){(const uint8_t *)"missing", 7}, &files));
    CHECK(files.rows == 2 && files.last_ns >= files.first_ns);
    CHECK(!halo_row(view, 0, NULL));
    halo_record row = {0};
    CHECK(!halo_row(view, (uint32_t)all.rows + 1, &row));
    const uint8_t *first = NULL;
    size_t seen = 0;
    for (uint32_t i = 1; i <= all.rows; ++i) {
        CHECK(halo_row(view, i, &row) && row.id == i);
        CHECK(inside(input, row.name) && inside(input, row.ty));
        if (row.kind.len != 4 || memcmp(row.kind.data, "file", 4)) continue;
        ++seen;
        CHECK(row.len == 131072 + 3 && row.offset == 0);
        halo_span part;
        for (uint32_t pos = 0; pos < row.len; pos += (uint32_t)part.len) {
            CHECK(halo_chunk(view, i, pos, &part));
            CHECK(inside(input, part) && part.len);
            if (pos < 131072) {
                CHECK(part.len == 65536 && !part.data[0] && !part.data[65535]);
                if (!first) first = part.data;
                CHECK(first == part.data);
            } else {
                CHECK(part.len == 3 && !memcmp(part.data, "end", 3));
            }
        }
        CHECK(!halo_chunk(view, i, row.len, &part));
        CHECK(halo_chunk(view, i, 65535, &part));
        CHECK(part.len == 1 && part.data == first + 65535);
    }
    CHECK(seen == 2);
    halo_close(view);
    halo_close(NULL);
#ifdef _WIN32
    CHECK(UnmapViewOfFile(map) && CloseHandle(section) && CloseHandle(file));
#else
    CHECK(!munmap(map, size));
#endif
    puts("Halo C ABI passed. Two files, four identical blocks, one borrowed address.");
    return 0;
}
