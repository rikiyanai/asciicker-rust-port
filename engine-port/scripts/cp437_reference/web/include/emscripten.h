// Stands in for the header of Emscripten when check_game.sh compiles the sources of the web game with
// g++. Code in JavaScript is left out, so the result cannot run a page.
#pragma once
#define EMSCRIPTEN_KEEPALIVE __attribute__((used))
#define EM_ASM(...) ((void)0)
#define EM_ASM_INT(...) 0
#define EM_ASM_DOUBLE(...) 0.0
#ifdef __cplusplus
extern "C" {
#endif
double emscripten_get_now(void);
void emscripten_set_main_loop(void (*frame)(void), int fps, int forever);
#ifdef __cplusplus
}
#endif
