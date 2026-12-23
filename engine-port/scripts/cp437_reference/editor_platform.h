// Included before every source of the C++ editor, so that it compiles with MinGW.
#pragma once
#include "stable_qsort.h"
#ifdef __cplusplus
#include <direct.h>
#include <unistd.h>
#define mkdir(path, mode) _mkdir(path)
inline void _CrtDumpMemoryLeaks() {}
#endif
