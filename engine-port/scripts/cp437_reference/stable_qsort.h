// Included before every source of an engine. The order of equal elements after qsort
// depends on the C library and decides which of two equally near objects is seen. This is
// the merge sort of the GNU library, on which the servers of the game run.
#pragma once
#include <stdlib.h>
#include <string.h>

static inline void stable_qsort(void* base, size_t count, size_t size,
                                int (*compare)(const void*, const void*))
{
    if (count < 2) return;
    char* items = (char*)base;
    const size_t half = count / 2;
    stable_qsort(items, half, size, compare);
    stable_qsort(items + half * size, count - half, size, compare);
    char* copy = (char*)malloc(half * size);
    memcpy(copy, items, half * size);
    size_t low = 0, high = half, to = 0;
    while (low < half)
    {
        const int take_low = high == count || compare(copy + low * size, items + high * size) <= 0;
        memmove(items + to++ * size, take_low ? copy + low++ * size : items + high++ * size, size);
    }
    free(copy);
}
#define qsort stable_qsort
