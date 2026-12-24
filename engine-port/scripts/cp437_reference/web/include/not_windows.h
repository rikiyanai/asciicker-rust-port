// Included before every source by check_game.sh. The headers of the compiler need to know that this is
// Windows, the sources must not: the browser takes the way of the other systems.
#pragma once
#ifdef __cplusplus
#include <algorithm>
#include <atomic>
#include <functional>
#include <map>
#include <mutex>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <vector>
#endif
#include <assert.h>
#include <ctype.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <float.h>
#include <inttypes.h>
#include <limits.h>
#include <locale.h>
#include <malloc.h>
#include <math.h>
#include <pthread.h>
#include <sched.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/types.h>
#include <time.h>
#include <unistd.h>
#undef _WIN32
#undef __WIN32
#undef __WIN32__
#undef WIN32

// What Windows lacks, and Emscripten has.
#define F_GETFL 3
#define F_SETFL 4
#define O_NONBLOCK 0x4000
static inline int fcntl(int file, int command, ...) { return 0; }
