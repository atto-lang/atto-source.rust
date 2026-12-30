// Generated x86-64 kernel, driven directly. Write a new little-endian trace.
#include <stdint.h>
#include <stdio.h>

void rir2_forward(uint64_t *);
void rir2_inverse(uint64_t *);

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    FILE *out = fopen(argv[1], "wbx");
    if (!out) return 2;
    uint64_t r[] = {1, 0};
    for (int back = 0; back <= 1; ++back) {
        for (unsigned j = 0; j < 1000000; ++j) {
            uint64_t i = back ? 1000000 - j : j + 1;
            uint64_t x = i * UINT64_C(0x9e3779b97f4a7c15);
            uint64_t mail = x << 17 | x >> 47;
            r[1] = mail;
            (back ? rir2_inverse : rir2_forward)(r); if (r[1] != mail)
                return 1;
            for (int shift = 0; shift < 64; shift += 8)
                if (fputc((int)((r[0] >> shift) & 255), out) == EOF) return 2;
        }
        if (r[0] != (back ? 1 : UINT64_C(769974851575993129))) return 1;
    }
    return fclose(out) ? 2 : 0;
}
